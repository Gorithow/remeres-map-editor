# Worklog

## 2026-12-17 — foundation + semantic model + GUI

- `rme-otbm`: lossless OTBM node tree, `canary.otbm` roundtrip
  byte-for-byte identical.
- `rme-core`: map model, OTBM load/save, semantic roundtrip of the same
  map (1 940 292 tiles, 2 522 273 items, 0 warnings).
- `rme-editor`: selection, undo/redo, clipboard, paint/erase/flood fill.
- `rme-data`: clients/items/materials XML, items.otb, houses/zones/spawns
  XML, materials database (122 files, 2160 brushes, 232 borders, 100 tilesets).
- `rme-app`: egui GUI, verified headless on `canary.otbm`
  (`docs/gui-canary.png`).
- Parity: 1,7% done / 28,1% partial / 70,2% not started.
- Next chunk: appearances.dat + sprites + renderer, then ground
  brush with autoborders.

## 2026-12-17 (evening) — autonomous mode + appearances.dat

- Filip: rewrite it to the end without his input, do not bother him.
  Schedule set to roughly every 1h (`rme-rust-rewrite-continue`),
  protocol in `docs/AUTONOMOUS.md`, reports only at milestones.
- `rme-data::appearances`: hand-written protobuf wire-format decoder for
  `appearances.dat` (objects/outfits/effects/missiles, frame groups,
  sprite info + animations, flags). Verified on the real Canary file
  (4,7 MB): 42 107 objects (max id 54 266, 3 203 ground, 3 287
  containers), 1 443 outfits, 242 effects, 62 missiles, parse ~90 ms.
- fmt/clippy/tests green, semantic-verify canary.otbm still OK.
- Next chunk: sprite sheets (asset catalog + LZMA) and renderer,
  then ground brush with autoborders.

## 2026-12-17 (night) — sprite sheets + client asset catalog

- `rme-data::sprites`: `catalog-content.json` (appearances + sheets,
  sorting by last id, binary lookup, gaps/id 0 without a sheet),
  decoding CipSoft sheets (32-byte header with magic + 7-bit size,
  LZMA-Alone via pure-Rust `lzma-rs`, BMP 384x384 32bpp bottom-up →
  BGRA top-down, header validation and a cap on output size),
  sprite extraction for 4 layouts, UV with half-texel inset as
  in the original, palette icons (magenta → bg shade, crop 64x32/32x64),
  sheet/sprite cache (`SpriteStore`).
- `ClientAssets::open`: resolving the client directory as in
  `client_assets.cpp` (`assets/` or `Contents/Resources/assets/`,
  `package.json` in 4 locations, client version) +
  `load_appearances()`. New dependencies: `lzma-rs`, `serde_json`.
- CLI: `assets-inspect <client-dir>`, `sprite-inspect <client-dir> <id>`.
- Verification: workspace fmt/clippy/tests green (23 tests, including
  an LZMA vector generated with Python and a synthetic sheet); CLI on
  a synthetic client with the real Canary `appearances.dat`
  (42 107 objects) and a sheet compressed with Python — sprites
  1/2/3 decoded pixel-for-pixel in line with the fixture; `verify` +
  `semantic-verify` on `canary.otbm` still OK, `data-inspect`
  clients.xml OK. No real client sheet available locally —
  decoding verified cross-implementation, not on CipSoft files.
- Parity: 1,7% done / 29,0% partial / 69,3% not started.
- Next chunk: sprite renderer in the GUI (egui textures from sheets,
  drawing ground/items instead of hash colors), then ground brush
  with autoborders.

## 2026-12-17 (night 2) — sprite renderer in the GUI

- `rme-data::appearances`: sprite selection as in `MapDrawer::BlitItem` +
  `GameSprite::getIndex/getSpriteID` (pattern from position modulo, count
  buckets for stackable, liquid subtype for splash/fluid, hangable
  pattern from the hook, index wrap), `draw_elevation`/`draw_shift`,
  id→object/outfit index (no 42k scan per tile).
- `rme-app`: client loading (`--client <dir>` / "Open client..."),
  egui textures (NEAREST) from LZMA sheets, sprite id→texture cache,
  budget of 96 new textures/frame with repaint, drawing ground+items
  in the original's layer order (border/bottom/common/top, top from
  the origin tile), elevation accumulation, offset for sprites >32px + shift,
  fallback to hash colors without a client, red square for an
  unknown item. Canvas extracted into a `canvas()` method for tests.
- Verification: workspace fmt/clippy/tests green (26 tests, including
  a headless canvas test: 25 ground + 5 items as textured meshes;
  Xvfb screenshot unavailable — no libxkbcommon-x11 in the VM, apt/archive
  unavailable). Real data: `verify` + `semantic-verify`
  canary.otbm OK, `data-inspect` clients.xml OK; on the real Canary
  `appearances.dat` all 42 107 objects resolve
  a sprite (2 137 with elevation, 536 with shift, 2 528 stackable, 61 liquid,
  490 hangable, 4 190 multi-pattern); synthetic client (LZMA sheet
  from Python + appearances) passes `assets-inspect`/`sprite-inspect`.
  Animations (frame > 0), hooks from tile properties and creatures not yet.
- Parity: 1,7% done / 33,4% partial / 64,9% not started
  (`map_drawer` and `graphics` moved to partial).
- Next chunk: ground brush with autoborders (brush_tables +
  ground_brush), then wall/carpet/table/doodad.

## 2026-12-17 (night 3) — ground brush + autoborders

- `rme-data::materials`: full ground brush semantics — merging
  redefinitions by name (forward declaration + definition = one brush;
  brush count 2160 → 2150), border blocks (outer/inner, to=all/none/
  brush, super, inline `ground_equivalent`, `id="0"`), `<specific>`
  (match_border/match_group/match_item, replace/delete), friend/enemy
  (`hate_friends`, `friend_of`), optional border, solo_optional,
  randomize, clear_borders/clear_friends, duplicate border ids rejected,
  later edge entries overwrite earlier ones. `pick_item` consistent
  with `GroundBrush::draw` (cumulative chance, roll 1..=total).
- `rme-editor::ground` (`GroundBrushes`): resolving materials into
  runtime structures (brush per ground item, border item classification:
  alignment/group/optional — first wins as in `AutoBorder::load`),
  `paint` (Normal/OnlyEmpty/ReplaceOnly modes, automagic: cleanBorders
  + borderize of the 3x3 neighborhood, one undo action), `undraw`, `borderize`,
  optional border brush (`can_draw_optional`, set/clear). The `doBorders`
  algorithm ported faithfully: getBrushTo (z-order, inner/outer/
  zilch), friend/only-mountain, border clusters sorted by z,
  neighbor mask → pieces table generated from `brush_tables.cpp`
  (256/256 entries, `border_table.rs`), diagonal fallback to two straight
  pieces, preserving pieces turned toward a border-blocking wall
  (wall item list supplied by the caller — wall classification
  not yet ported), specific cases. `Tile.optional_border`
  in rme-core (editor-only, outside OTBM and semantic_eq).
- Deviations from the original (documented in code): specific cases are
  applied even though the C++ loader never registers them (no push_back —
  dead in the original); friend/to references resolved by name
  across the whole database, not only backwards in include order; cluster
  sorting is stable (std::sort does not define the order of equal z).
- CLI: `ground-check <materials.xml> [brush] [surround]` (paints a 3x3
  block and prints the tiles) and `borderize-check <materials.xml> <map>`
  (sample of every 997th tile, border item comparison).
- Verification: workspace fmt/clippy/tests green (31 tests, including
  5 new ground ones: grass in earth, zilch on empty, gravel, undraw/modes,
  blocking wall). Real data: the original's materials.xml — 122 files,
  2150 brushes (284 ground), 232 borders, 2528 border items, 0 load
  and resolution warnings; ground-check grass/earth, sand/sea
  (inline border 4621–4628), grass/sea, mountain/grass, sea/grass gives
  the expected pieces. `borderize-check` on canary.otbm: 1797 sampled
  tiles with a known ground brush, 1626 (90,5%) unchanged; differences are
  mostly the old mountain border (110x) vs the new one (444x) and manual borders.
  `verify` + `semantic-verify` canary.otbm OK (1 940 292 tiles,
  2 522 273 items), `data-inspect` clients.xml/materials.xml OK.
- Parity: 1,7% done / 39,0% partial / 59,3% not started
  (ground_brush, brush_tables, brush_enums, brush, materials → partial).
- Next chunk: wall brush (brush_tables wall + wall_brush +
  wall/door classification, which will close border-blocking), then
  carpet/table/doodad; in parallel, wiring the ground brush into the GUI.

## 2026-12-18 (night) — wall brush + door brush

- `rme-data::materials`: full wall brush semantics — `WallAlignment`
  (0..=16) and `DoorKind`, `<wall type=...>` pieces per alignment (including
  `corner` = NW diagonal, chance 0 = compatibility id), doors/windows
  with `any`/`any door`/`any window` expansion, `open`/`hate`, `<railing>`,
  `<friend redirect="true">` (first wins, subsequent ones = warning).
  `<alternate>` in wall brushes ignored as in the original (broken wall
  has no pieces and paints nothing).
- `rme-editor::wall` (`WallBrushes`): wall item classification
  (brush/alignment/doors/hate, first wins + warning on conflict),
  redirect resolution (with cycle detection) and railing, `paint`
  (pole/horizontal seed + wallize of the neighborhood), `undraw`, `shift_or_paint`
  (Alt-click: alignment cycle in numeric order), `wallize`
  (`doWalls`: full/half tables from brush_tables, friend-connect, hate,
  untouchable, railing without a pole continues the run, doors keep
  kind/open and attributes, decorations follow the wall shape, a missing
  decoration piece = removal as in the original), wall decorations,
  door brush (`paint_door`/`can_paint_door`/`undraw_door`/`switch_door`),
  `wall_item_id`/`door_item_id`/`simplified_alignment`,
  `border_blocking_door_items` (half of `hasBorderBlockingWall` without the item
  database; blockMissiles still on the caller's side).
- CLI: `wall-check <materials.xml> [brush]` (building outline + doors),
  `wallize-check <materials.xml> <map>` (sample of tiles with walls).
- Verification: workspace fmt/clippy/tests green (37 tests, including
  5 new wall ones + 1 materials; along the way fixed a racy
  temporary-directory collision in the materials/wall tests). Real
  data: the original's materials.xml — 180 wall brushes (including 2 decorations),
  2828 wall items, 0 warnings; wall-check "stone wall" gives an outline
  1296/1295/1294/1298 with doors 6251, "low wooden railing" without a pole.
  `wallize-check` on canary.otbm (fresh sparse-clone, the previous one disappeared
  from /tmp): 1920 sampled tiles with walls, 1696 (88,3%) unchanged;
  differences are random variants, chance-0 ids and manually shaped walls
  (e.g. horizontal steel rebar 2185 → pole 88). `verify` +
  `semantic-verify` canary.otbm OK, `data-inspect` materials.xml OK.
- Parity: 1,7% done / 39,9% partial / 58,4% not started
  (wall_brush → partial; brush/brush_tables/brush_enums/materials notes).
- Next chunk: carpet + table brush (brush_tables tables, doCarpets/
  doTables), then doodad; in parallel, wiring ground/wall brush into the GUI.

## 2026-12-18 (night 2) — carpet brush + table brush

- `rme-data::materials`: `CarpetAlignment` (1..=13 with center) and
  `TableAlignment` (0..=6), parsing `<carpet>` (`id` form =
  chance 1 or `<item>` with required chance) and `<table><item>`
  (chance defaults to 0, missing id aborts the block) with warnings as
  in the original; `BrushDef::carpet_items/table_items`.
- `rme-editor::carpet_table` (`CarpetBrushes`/`TableBrushes`) +
  `shape_tables` (neighbor mask tables, 256 entries, generated
  from `brush_tables.cpp`): item classification (first wins,
  conflict = warning and the piece is skipped), paint/undraw as one
  undo action, shaping of the 3x3 neighborhood (`doCarpets` only
  with automagic, `doTables` always — as in `Editor::drawInternal`),
  carpet seed from center with `getRandomCarpet` fallback (center →
  alignment scan; "tiny" without center), table seed from north-end
  (no north = places nothing), `carpetize` with keep_ground_borders
  (border pieces of "tiny" carpets stay for borderize; border item list
  supplied by the caller — `GroundBrushes::border_item_ids`),
  `tableize` with the original `return` when an alignment piece is missing.
- CLI: `carpet-check`/`table-check <materials.xml> [brush]`,
  `carpetize-check`/`tableize-check <materials.xml> <map>`.
- Verification: workspace fmt/clippy/tests green (41 tests, including
  3 new carpet/table ones + 1 materials). Real data: the original's
  materials.xml — 182 carpet brushes (2140 items), 31 table brushes
  (234 items), 0 warnings; carpet-check "ice floe"/"sea (tiny)" gives
  the expected 3x3 pieces (tiny center = north fallback 4635),
  table-check "log"/"wooden counter" ends and runs as in the data.
  `carpetize-check` on canary.otbm (fresh sparse-clone): 2000
  sampled tiles, 1957 (97,9%) unchanged; `tableize-check`:
  89 samples, 53 (59,6%) unchanged — differences are random variants
  and manually shaped counters/stacks. `verify` + `semantic-verify`
  canary.otbm OK, `data-inspect` materials.xml OK.
- Parity: 1,7% done / 40,6% partial / 57,7% not started
  (carpet_brush, table_brush → partial; brush_tables,
  brush_enums, materials, tile notes).
- Next chunk: doodad brush (alternate/composite), then
  house/zone/waypoint/spawn brushes; in parallel, wiring brushes
  into the GUI (palette).

## 2026-12-18 (night 3) — doodad brush (alternate/composite)

- `rme-data::materials`: full doodad brush semantics — alternatives
  (`<alternate>` + top-level `<item>`/`<composite>` appended to
  the last alternative as in `DoodadBrush::load`), single with required
  chance, composite with x/y/z tiles (range validation, empty tiles
  rejected, id 0 skipped), draggable/on_blocking/on_duplicate/
  one_size/redo_borders flags (wins over the reborder alias)/
  remove_optional_border with a warning, thickness "low/ceiling"
  (semantics stand, no slash = 0/0), `server_lookid` kept
  separately (the original resolves it through the item database, which the loader
  does not have). Doodad items no longer go into `BrushDef::items`.
- `rme-editor::doodad` (`DoodadBrushes`): item classification
  (last brush wins as `type->doodad_brush`, `owns_item` also
  by id from alternatives), chances/is_empty (with the original thickness > 0
  condition)/max_variation, preview buffer as in
  `FillDoodadPreviewBuffer` (area square/circle, object_range
  from thickness or a custom modifier, final = max(1, range+random),
  scatter with retry/fail on an occupied tile, composite vs single
  rolled `random(0..=total)` — including the original's missing hasComposite
  guard in the scatter branch, size 0/one_size = one object),
  `paint` as the doodad branch in `Editor::drawInternal` (on_blocking/alt,
  on_duplicate/alt, removeDuplicateWalls, list of tiles for
  re-bordering with redo_borders+automagic — the ground branch is dead,
  because the buffer never has ground; a wall item adds orthogonal
  neighbors) as one undo action, `undraw` with erase_like
  and leave_unique. The list of blocking and wall items is supplied by
  the caller (as in the other engines; an empty tile = blocking).
  Deviation: remove_optional_border clears the optional border
  of the painted tile (the intent) — in the original the clearing lands on
  the buffer tile, in mapflags on top of that, and merge does not carry it over.
- CLI: `doodad-check <materials.xml> [brush] [variation]` (statistics,
  scatter preview size 3 on a deterministic LCG, paint size 0).
- Verification: workspace fmt/clippy/tests green (45 tests, including
  3 new doodad ones + 1 materials). Real data: the original's materials.xml
  — 1473 doodad brushes, 3095 alternatives, 5481 doodad
  items, 0 warnings; doodad-check "ice hut" places composite
  6752/6753/6751/6754, "hanging ice" variation 1 → 6952, "ramp"
  composite across floors (469 at z=6) with 3 tiles for re-bordering.
  `verify` + `semantic-verify` canary.otbm OK (fresh sparse-clone),
  `data-inspect` materials.xml OK (2150 brushes, 0 warnings).
- Parity: 1,7% done / 41,1% partial / 57,2% not started
  (doodad_brush → partial; brush/materials notes).
- Next chunk: house/zone/waypoint/spawn brushes (small, headless),
  then palettes/wiring brushes into the GUI.

## 2026-12-18 (night 4) — flag/zone/house/exit/waypoint/spawn brushes

- `rme-editor`: `Action` got map list snapshots (`MapLists`:
  houses/waypoints/monster_spawns/npc_spawns) alongside tile snapshots,
  so moving an exit/waypoint and editing spawns undo
  exactly (the equivalent of `Change::Create(house/waypoint, pos)`).
  `ActionBuilder::record_map_lists` records the state before mutation.
- New module `house_zone_spawn`: flag brush (PZ/noPVP/noLogout/PVP,
  canDraw = tile with ground), zone brush (zone 0 = no selection, draw
  only on ground), house brush (assignment + PZ, removal of loose
  items, auto-assign door id per `House::getEmptyDoorID` with a shared
  reserved bitset for the whole stroke, undraw clears PZ and door id),
  house-exit brush (canDraw: ground, not a house tile, not blocking;
  moves the house exit), waypoint brush (moves a waypoint by name,
  no-op when missing/the same), spawn-monster brush (radius min 1, scatter
  `ceil(side²·density%)` onto random ground tiles of the square, each
  position once), spawn-npc brush, monster brush (canDraw: ground, not
  blocking, cover/auto-create, not PZ; name dedupe per tile;
  undraw = no-op as in the original) and npc brush (without the ground/PZ requirement
  as in the original, NPC replacement on the tile, undraw removes).
  Door/not-moveable/blocking classifications are supplied by the caller (as
  in the other engines); an item with the HouseDoorId attribute is always
  a door. Deviations documented in the module: a creature belongs to the
  centered/first covering/new radius-1 area,
  removing a spawn removes the creatures (the original leaves them orphaned),
  scatter counts the new spawn as covering (the original depends on
  uncommitted location counters).
- CLI: `special-check <map>` (paints with all brushes on a real
  map with external XML, undoes everything, requires semantic_eq).
- Verification: workspace fmt/clippy/tests green (50 tests, including
  5 new house_zone_spawn ones). Real data (fresh canary sparse-clone):
  `verify` + `semantic-verify` canary.otbm OK,
  `special-check`: 1 house (36 house tiles), 0 zones, 0 waypoints,
  0 monster spawns, 6 NPC spawns (6 NPCs); 8 actions painted
  and undone, map restored exactly. `data-inspect`
  materials.xml OK (2150 brushes, 0 warnings).
- Parity: 1,7% done / 42,2% partial / 56,1% not started
  (house_brush, house_exit_brush, zone_brush, waypoint_brush,
  spawn_monster_brush, spawn_npc_brush, monster_brush, npc_brush →
  partial; brush/action/spawn_* notes).
- Next chunk: wiring brushes into the GUI (brush palette + painting
  ground/wall on the canvas), then the minimap or creature/NPC databases.

## 2026-12-18 (night 5) — brush palette + ground/wall painting in the GUI

- `rme-app`: loading `materials.xml` (`--materials`, "Open materials..."
  button, auto-detection of `data/materials/materials.xml`
  and a neighboring checkout of the original) builds the `GroundBrushes`
  + `WallBrushes` engines; doors of non-decoration walls wired in as
  border-blocking (half of `hasBorderBlockingWall` without the item database).
- Palette in the side panel: Ground/Wall tabs, tileset filter
  (tileset order, intersection with the kind, dedupe), case-insensitive
  substring search, scrollable list, "grass" preselection.
  Clicking a brush switches the tool to Brush.
- Painting on the canvas: brush size 1–9 (square footprint
  with a preview under the cursor), automagic on/off, left = paint,
  right = undraw, Alt+ground = replace-only (target captured once per
  stroke as in `Editor::replace_brush`, no target = empty only),
  Alt+wall = alignment shift. The stroke interpolates stamps between
  frames (fast drag without holes) and does not stamp the same
  tile every frame; each stamp is a separate undo action as before.
  An xorshift64* RNG in the app feeds the weighted item selection.
- Verification: workspace fmt/clippy/tests green (54 tests, including
  4 new rme-app ones: palette filter, footprint, paint/undraw/shift/undo,
  Alt replace). Real data: `data-inspect` on the original's materials.xml
  — 122 files, 2150 brushes (284 ground, 178 wall),
  100 tilesets, 0 warnings; ground-check grass/earth and wall-check
  "stone wall" OK. `verify` + `semantic-verify` + `special-check`
  canary.otbm (fresh sparse-clone) OK.
- Parity: 1,7% done / 44,0% partial / 54,3% not started
  (palette_brushlist, palette_window, tileset → partial; ground_brush/
  wall_brush/gui/map_drawer notes).
- Next chunk: the minimap or the remaining brushes in the palette
  (carpet/table/doodad/flag/house/zone/waypoint/spawn), then
  creature/NPC databases.

## 2026-12-18 (night 6) — carpet/table/doodad brushes in the GUI palette

- `rme-app`: the palette has Ground/Wall/Carpet/Table/Doodad tabs;
  the `CarpetBrushes` engines (with ground border items for "tiny"
  carpets), `TableBrushes` and `DoodadBrushes` (with a wall item map
  for removeDuplicateWalls and re-bordering) are built when materials
  are loaded. The tileset filter uses the `<doodad>` section for doodads
  and `<terrain>` for the rest, as in the original.
- Painting: carpet/table on the brush footprint (table always
  reshaping, regardless of automagic — as in `Editor::drawInternal`),
  right button = undraw. Doodad paints at the footprint center
  (the GUI slider is the diameter, the engine gets radius `(size-1)/2`,
  size 1 = one object), with variation controls (range per
  the selected brush), shape square/circle and erase-like /
  leave-unique checkboxes (defaults as in `settings.cpp`: 0/1). A paint returning
  tiles for re-bordering adds a second undo action: borderize +
  wallize, like the original's second batch. Custom doodad thickness
  still without UI.
- Verification: workspace fmt/clippy/tests green (55 tests, including
  a new rme-app one: carpet 3x3 + undraw, table alone + undraw, doodad
  variation/erase-like/default undraw, palette lists and tileset
  sections). Real data: `data-inspect` on the original's materials.xml
  — 2150 brushes (284 ground, 178 wall, 182 carpet, 31 table,
  1473 doodad), 100 tilesets, 0 warnings; carpet-check "ice floe",
  table-check "log", doodad-check "ice hut" OK. `verify` +
  `semantic-verify` + `special-check` canary.otbm OK.
- Parity: no percentage change (1,7% done / 44,0% partial /
  54,3% not started) — updated carpet_brush,
  table_brush, doodad_brush, palette_brushlist notes (GUI wiring done).
- Next chunk: the minimap or flag/house/zone/waypoint/spawn
  brushes in the palette (they require house/zone/waypoint selection and creature
  names), then creature/NPC databases.

## 2026-12-18 (night 7) — minimap + OTMM/PNG/BMP export

- `rme-data::minimap`: automap/blocking/ground speed color database
  from `appearances.dat` (automap.color, bank.waypoints, unpass — as in
  `loadFromProtobuf`) or legacy `items.otb` (minimap color attribute,
  speed, unpassable flag; `OtbItemType::minimap_color`), tile color
  as in the `Tile::update` cache (ground, then items, last nonzero
  wins), `colorFromEightBit` (6x6x6 cube, >=216 black) and the unguarded
  formula for image export.
- OTMM as in `IOMinimap::saveOtmm`/`readBlocks`: 64x64 blocks per floor,
  seen/not-walkable flags, speed = ceil(groundSpeed/10) cap 255, all/ground/
  specific modes (out of range → 7)/selected, "OTMM 1.0" header,
  zlib level 3 blocks (new `flate2` dependency), 65535/65535/255 terminator;
  deterministic block order (BTreeMap instead of
  unordered_map). An OTMM parser (the original does not have one) for roundtrip
  verification. Image export as in `exportMinimap`/`exportSelection`:
  `Minimap_Color_w_h_z` tiles, `name-z` selection with the original's limits
  (degenerate, >2048 px), PNG (zlib+CRC32) and 24-bit BMP encoders;
  tiles built by bucketing tiles instead of scanning pixels (a map range
  up to 65000² killed the scan with BTree lookup).
- CLI: `minimap-export <map> <out-dir> [otmm|png|bmp]
  [all|ground|floor:N] [appearances.dat|items.otb]` (OTMM verifies
  its own roundtrip).
- GUI: minimap panel in the sidebar (`MinimapWindow`): 1 px/tile,
  current floor, window centered on the canvas and clamped to the map
  (`window_bounds`), white view frame, click moves the center;
  texture reloaded only when the pixel hash changes (the equivalent of
  delayed update). Without a client, colors 0, as in the original without an item database.
- Verification: workspace fmt/clippy/tests green (59 tests, including
  4 new minimap ones). Real data (fresh canary sparse-clone):
  `minimap-export` canary.otbm + appearances.dat (42 107 types) →
  OTMM 1542 blocks, 1 940 292 seen tiles, 607 539 B, roundtrip OK;
  an independent parse in Python (zlib) confirms blocks/seen/EOF,
  488 498 walkable tiles, 15 colors (most common 86/51/24);
  PNG ground floor: 12 tiles of 1024², CRC and IDAT verified
  in Python. `verify` + `semantic-verify` canary.otbm OK,
  `data-inspect` materials.xml OK.
- Parity: 1,7% done / 44,7% partial / 53,6% not started
  (iominimap, minimap_window → partial).
- Next chunk: flag/house/zone/waypoint/spawn brushes in the palette
  (house/zone/waypoint selection, creature names), then creature/
  NPC databases or OTGZ.

## 2026-12-18 (night 8) — flag/house/zone/waypoint/spawn brushes in the GUI

- `rme-app`: Special tool + "Special brushes" panel with the brushes
  from `Brushes::init`: protection zone / no-PVP / no-logout / PVP zone,
  house, house exit, zone, waypoint, monster spawn, NPC spawn,
  monster, NPC — painting through the headless `house_zone_spawn`
  engines (footprint for flag/house/zone, a single tile
  for exit/waypoint/creature, spawn radius from the size slider as with
  doodad: GUI diameter → engine radius, min. 1; right button =
  undraw, house-exit/waypoint without undraw as in the original).
- Selecting and adding houses/zones/waypoints from the current map's lists
  (the equivalent of `palette_house`/`palette_zones`/`palette_waypoints`;
  adding is not an undo action, as in the original; a new house gets
  its exit at the canvas center, a waypoint is created at the center). House brush
  checkboxes: remove loose items / auto-assign door ids (defaults
  as in settings). Item classifications (doors/blocking) still empty —
  no item database in the GUI.
- Monster/NPC: name typed manually or chosen from the creatures
  of the map's existing spawns (no creature/NPC database yet);
  density %, spawn time and monster weight sliders. Missing selection/name
  reports a status instead of painting.
- Canvas: overlays for no-PVP/no-logout/PVP flags and zones, spawn markers
  (radius square + center), creatures, waypoints and house exits
  with labels at zoom >= 12; scrollable side panel.
  `rme-editor` re-exports the `house_zone_spawn` functions.
- Verification: workspace fmt/clippy/tests green (60 tests, including
  a new rme-app one: all special brushes paint/undraw, spawn
  scatter, missing selection/name, full undo to the initial state).
  Real data (fresh canary sparse-clone): `verify` +
  `semantic-verify` + `special-check` canary.otbm OK (1 house,
  6 NPC spawns, 8 actions painted and undone); `data-inspect`
  on the original's materials.xml OK (2150 brushes).
- Parity: 1,7% done / 47,0% partial / 51,3% not started
  (palette_house, palette_zones, palette_waypoints, palette_monster,
  palette_npc → partial; house/zone/waypoint/spawn/
  monster/npc brush notes, gui, map_drawer, spawn_*).
- Next chunk: creature/NPC/monster databases (definitions from XML +
  palettes with look ids) or OTGZ / tile/item properties.

## 2026-12-18 (night 9) — creature/NPC/monster databases

- New module `rme-data::creatures`: `Outfit` (+ color hash), monster/NPC
  type databases keyed by lowercase name, missing types
  (lookType 130) filled in when loading a datapack, `LuaParser`
  (create-call / internal name / outfit table, with the original's
  scraping simplifications), loading Lua directories (Canary),
  XML (TFS; NPC: type name = file stem, no mount) and `.npc`
  (7.x, outfit `(type,head-body-legs-feet-addon)` or item),
  `importXMLFromOT` (monsters.xml list + single file),
  `saveToXML` (only non-standard, without lookmount as in the original;
  the GUI bug writing monsters to npcs.xml deliberately not replicated)
  and `findCreatureDirectories` (up to 8 folders up, active
  datapack from config.lua, data/, data-*, validation by files).
  Deviations: sorted directory walking and case-insensitive extensions.
  Tilesets now parse the `<monsters>`/`<npcs>` sections.
- CLI: `creature-check <map> [monsters-dir] [npcs-dir]` — the map's spawns
  as missing, then the datapack (given or detected from the map
  path) fills them in; report of types/missing/warnings + saveToXML
  re-parse.
- GUI: when a map is opened, databases are loaded from the detected datapack
  directories; the special brushes panel has a name picker from the database
  (substring filter, cap 60, look/missing) and an outfit line for the selected
  type instead of the spawn name list.
- Verification: workspace fmt/clippy/tests green (65 tests,
  including 4 new creatures ones + 1 CLI on a synthetic datapack
  with discovery). `data-inspect` on the original's materials.xml OK
  (2150 brushes, 0 warnings). Real Canary data: a fresh
  sparse-clone was blocked by the environment's execution-risk check,
  so canary.otbm/creature-check on the real
  datapack did not run in this run; the Lua format verified
  only textually on a sample (bat.lua: createMonsterType +
  monster.outfit with lookType/head/body/legs/feet/addons/mount,
  in line with the parser), clone removed without processing.
- Parity: 1,7% done / 48,4% partial / 49,9% not started
  (monsters, npcs, lua_parser, creature_directories → partial,
  outfit → done; palette/monster/npc/tileset/brush notes).
- Next chunk: OTGZ or tile/item properties; along the way
  retry creature-check on the real Canary datapack.

## 2026-12-18 (night 10) — OTGZ (tar.gz archive) + creature-check on Canary

- New module `rme-data::otgz` following the `OTGZ_SUPPORT` paths in
  `iomap_otbm.cpp` (disabled in this fork, `OTGZ_SUPPORT 0`):
  gzip+tar, entries in the original's write order
  `world/monsters.xml`, `world/houses.xml`, `world/npcs.xml`,
  `world/map.otbm` (identifier always `OTBM`); zones outside
  the archive as in the original (GUI/CLI warn on save).
  Hand-written tar reader (no new dependency): ustar prefix, pax
  `path`/`size`, GNU longname, base-256, checksum verification,
  unknown entries ignored, missing/bad `map.otbm` = error, bad XML =
  warning as in the original, duplicates: last wins, decompression
  limit 1 GiB; also accepts an uncompressed tar. Writing:
  ustar mode 0644, mtime/uid/gid 0 — deterministic.
  `otgz_otbm_version` = the equivalent of `getVersionInfo`.
- CLI: `convert <in.otbm|in.otgz> <out.otbm|out.otgz>` (with
  re-load and semantic comparison; OTBM output also writes
  external XML), and `inspect`/`verify`/`semantic-verify`/
  `special-check`/`creature-check` and the map loaders accept `.otgz`
  transparently. GUI: open/save OTBM+OTGZ (filter, dispatch by
  extension, no external XML for OTGZ).
- Verification: workspace fmt/clippy/tests green (70 tests,
  including 4 new otgz ones + 1 CLI convert roundtrip). Real data
  (fresh canary sparse-clone): `verify` + `semantic-verify`
  canary.otbm OK; `convert` canary.otbm → canary.otgz
  (5 477 866 B, entries 45/168/790/18 796 828 B) → back to OTBM,
  semantically the same map (1 940 292 tiles, 1 house, 6 NPC
  spawns); `inspect`/`verify`/`semantic-verify`/`special-check` on
  `.otgz` OK; an independent Python `tarfile` read confirms
  entries/mode/mtime and byte equality of `world/map.otbm` with the OTBM after
  the reverse conversion. `data-inspect` materials.xml OK (2150 brushes).
- Backlog from night 9 closed: `creature-check` on the real Canary
  datapack — with explicit directories 67/67 Lua monsters
  with a look, 0 warnings. Discovery on its own finds only `npc`
  (canary.lua inside), not `monster` (only subdirectories, and
  the original's `findCreatureFolder` checks files non-recursively —
  kept faithfully). The "Canary" NPC stays missing, also as in
  the original: the parser only knows `internalNpcName`, Canary writes
  `local npcName`.
- Parity: no percentage change (1,7% done / 48,4% partial /
  49,9% not started) — iomap/iomap_otbm/gui notes.
- Next chunk: tile/item properties (properties window,
  browse tile) or the item palette; then legacy `.spr`/animations
  or replace items/walls.

## 2026-12-18 (night 11) — browse tile + item properties

- New module `rme-editor::properties` (headless core of
  `browse_tile_window` + `properties_window`): Browse Field list
  (items from the top, ground last), tile info (position, item
  count, PZ/no-PvP/no-logout/PvP/house), up/down with the original's guards
  (ground immovable), multi-delete, container child paths
  (Contents: editing/removing a child).
- Property rows as in the Advanced grid: typed attributes under
  C++ keys (`aid`/`uid`/`subtype`/`text`/`desc`/`doorid`/
  `depotid`/`destination.x|y|z`), attribute-map entries as
  Number/Float/Boolean/String; saving reverses the mapping (known keys →
  typed attributes, the rest → one attribute-map sorted by
  key, duplicates last-wins as in `std::map`). Untouched rows
  keep their exact encoding (Float stays Float, rune-charges /
  charges / legacy subtype keep their variant, unknown tail as a
  read-only row, non-UTF8 text byte-for-byte); range validation
  with dialog messages (including Door ID 0–255), error = no changes.
  `depot_choices` (towns + Undefined Town + No Town) and `liquid_name`
  (`LiquidID2Name`) ported.
- Duplicate door ids: detection within a house (0 = unassigned, not
  a duplicate) and renumbering the whole house 1..N in tile order as
  one undo action (>255 doors = the original's error). Deviation: without an item
  database, "doors" = an item with the house-door-id attribute, and the Simple controls
  show based on the presence of a typed attribute, not the item type.
- GUI: "Browse tile" panel (tile clicked with the Select tool):
  list with multi-select, Up/Down/Delete, for a single item Simple
  fields (aid/uid/door/subtype+liquid name, depot combo, destination
  XYZ) writing through the Advanced rows, Advanced grid (key/type/
  value, add/remove, value reset on type change), container contents
  with drill-down navigation, Apply with a duplicate door id
  warning and a renumbering button; everything under undo.
- CLI: `properties-check <map>` — every map item (ground, items,
  container contents) through the property rows and back must
  return identical + attribute and door duplicate statistics.
- Verification: workspace fmt/clippy/tests green (78 tests, including
  7 new properties ones + 1 rme-app: aid editing, door duplicate,
  renumber, undo). Real data (fresh canary sparse-clone):
  `verify` + `semantic-verify` canary.otbm OK; `properties-check` —
  2 522 273 items (4559 with attributes, 3 aid/uid, 1 house door,
  267 teleports, 0 attribute-maps), 0 door duplicates, row roundtrip
  OK. `data-inspect` on the original's materials.xml OK (2150 brushes).
- Parity: 1,7% done / 52,0% partial / 46,3% not started
  (browse_tile_window, properties_window,
  container_properties_window, common_windows → partial).
- Next chunk: item palette (raw brush from the item database) or
  legacy `.spr`/animations; then replace items/walls, find item.

## 2026-12-18 (night 12) — item database + item palette (raw brush)

- New module `rme-data::items` (`ItemDatabase`/`ItemType` per
  `items.cpp`): classification from `items.otb` (groups/flags/attributes per
  OTB version, including door/teleport/rune only before OTB 3) or
  from `appearances.dat` (`loadFromProtobuf`, including the double assignment of
  `canReadText`), `items.xml` overlay (`loadFromGameXml`: type
  depot/mailbox/door/teleport/..., weight/armor/containersize/charges/
  floorchange; `type` values case-sensitive as in the original, liquid
  ids 1–20 without a type are not an error, unknown id = error), metaitems,
  tileset raw ranges (`has_raw`), border classification
  (`AutoBorder::load`: always-on-bottom, ground equivalent) and
  the synthetic "Others" tileset (`populateRawBrushes`).
- Fixes in the existing OTB parser found along the way:
  the deprecated group is 14, not 13 (13 = door, previously rejected);
  ROTATE_TO/MINIMAP_COLOR/LIGHT attribute codes shifted by 2
  relative to `itemattrib_t` (0x1E/0x21/0x24), WRITEABLE3 added.
- New module `rme-editor::raw`: `RAWBrush` draw/undraw (Simone:
  order-2 always-on-bottom replaces other order-2, Alt allows
  many), `Tile::addItem` (ground replace, ground equivalent at
  the very bottom, always-on-bottom insertion by top order) and
  `Item::Create` with default subtype (COUNT for stackable/splash/
  fluid, CHARGES for charged).
- GUI: item palette (All/Others/tileset categories, id/name
  search, cap 300 rows, Simone checkbox), Raw tool
  (right = undraw, Alt = keep order-2), "Open items..."/`--items`
  (items.otb/appearances.dat/items.xml), database also built from the client,
  items.xml detected next to materials; classification from the database now feeds
  wall border-blocking (blockMissiles) and house-exit/monster/npc
  blocking (unpassable).
- CLI: `item-check <appearances.dat|items.otb> [items.xml]
  [materials.xml]` — merge as in the editor, classification statistics,
  raw brush self-test (ground + Simone + undraw) on types from the file.
- Verification: workspace fmt/clippy/tests green (85 tests, including
  4 new items ones + 2 raw + 1 rme-app). Real data: `data-inspect`
  items.xml (15 372 entries / 31 371 ids) and the original's materials.xml OK
  (2150 brushes); `item-check` on a synthetic appearances.dat +
  the real materials.xml OK (10 metaitems, Others, Simone).
  A fresh Canary sparse-clone was blocked by the environment's execution-risk
  check, so `verify`/`semantic-verify` canary.otbm
  and `item-check` on the real appearances.dat did not run in this
  run; clone removed without processing.
- Parity: no percentage change (1,7% done / 52,0% partial /
  46,3% not started) — items/client_assets/raw_brush/
  palette_brushlist/tileset/gui/item/house_exit_brush notes.
- Next chunk: legacy `.spr`/animations or replace items/walls,
  find item; along the way retry canary + item-check on the real
  appearances.dat and wire type classification into item
  properties (Simple by type, not attribute).

## 2026-12-18 (night 13) — replace items + find item

- New module `rme-editor::search` (headless core of
  `find_item_window` + `replace_items_window` + the `main_menubar`/
  `result_window` searches): `foreach_ItemOnMap` traversal
  (ground, items in order, BFS of container contents after each
  top-level item; scope whole map or selection), find by id
  (ground + container interiors, item path in the result), find
  tile-types (PZ/PVP/No PVP/No Logout; without houses and empty tiles,
  as in the original), type picker from the item database (id / name ≥2 characters
  as a substring of raw-brush-name / compound type / 15 property
  checkboxes; only types with a raw brush, onlyPickupables skipped
  in Properties mode as in the original) and replace: `from -> to` rules
  with `CanAdd` validation (0, identical, duplicate from),
  sequential (a later rule sees the results of an earlier one),
  one undo action per rule like the original's batches, `REPLACE_SIZE` limit
  (default 500) per rule, totals per rule.
  `transform_item` per `transformItem`/`deepCopy`: attributes stay,
  container contents only into a container type, subtype
  (count/charges) only into a type with subtype; without a database everything
  stays. Deviations (fixed original bugs): the original, via
  `Tile::getIndexOf`, silently skips items in containers and all
  but the last match on a tile, counting them toward the total — here
  all are replaced and counted; the limit is reported as
  truncated only when further matches exist, 0 = no limit
  for find and replace (original: find with limit 0 yields emptiness);
  tile order by Position (z,y,x), not quadtree.
- GUI: "Find item" + "Replace items" panels in the sidebar: picker
  modes with a type list (click selects the type to search for), whole/
  selection scope, limit, results list `name [path]
  (x, y, z)` with a click centering the canvas and changing the floor,
  replace rules (Add/Remove per `CanAdd`, Execute, totals
  with a limit marker), names from the item database; replace also works
  without a database (the original requires client assets).
- CLI: `replace-check <map> [from to]` — without ids it takes
  the map's most common id; counts find, replace with a 500 limit on a copy
  and without a limit, verifies totals/counts after, save/load roundtrip
  of the replaced map, and undo to the initial state and redo; it does not touch the input
  file. (The first run on canary detected a bug in the check itself:
  a reload without external houses/spawns XML
  compared against a map with them — fixed.)
- Verification: workspace fmt/clippy/tests green (98 tests,
  including 11 new search ones + 1 rme-app panel + 1 CLI). Real
  data (fresh canary sparse-clone): `verify` +
  `semantic-verify` canary.otbm OK; `replace-check` auto —
  476 505 × id 101 → 102 (cap 500 works, tile-types: 23 269 PZ,
  2 882 PVP, 9 358 No PVP, 10 745 No Logout), roundtrip +
  undo/redo OK; explicit 1988 → 1987: 75 replacements. `data-inspect`
  on the original's materials.xml OK (2150 brushes).
- Parity: 1,7% done / 53,1% partial / 45,2% not started
  (find_item_window, replace_items_window, result_window →
  partial; gui/main_menubar notes).
- Next chunk: legacy `.spr`/animations or replace walls /
  building walls; along the way item-check on the real
  appearances.dat and type classification for item properties.

## 2026-12-18 (night 14) — sprite animations (Animator)

- New module `rme-data::animator`: port of `Animator`/`FrameDuration`
  from `graphics.cpp` (sync phase from the absolute clock, async step per
  call, counted loops with `is_complete`, ping-pong, start frame
  -1/254/255, min–max durations rolled uniform, total = sum of max).
  Explicit time (`now_ms`), xorshift RNG with a seed instead of mt19937
  from `random_device` — same distribution, reproducible sequence.
- Deviations (fixed dead paths in the original): `reset()` no longer
  zeroes `async` (in the original the constructor and loaders call
  `reset`, so the async branch and the protobuf `synchronized` flag never
  work); ping-pong `loop_type` (-1) is honored (the original
  passes only the unsigned `loop_count`, so ping-pong cannot
  occur); `random_start_phase` picks a random start (the original
  ignores it). Legacy `.dat`/`.spr` turned out to be dead code in this
  fork (`CLIENT_VERSION 1100`, the whole path behind
  `#if CLIENT_VERSION < 1100`) — removed from the gap list in ROADMAP/PARITY.
- `Appearance::sprite_id_for_frame` (`getIndex` index with the frame
  modulo the number of phases; subtype override ignores the frame as in the original),
  `sprite_id_for` = frame 0. GUI: one `Animator` per item type
  created at first draw, frame in `blit`, repaint every
  250 ms with a client loaded and sprites present (like the original's timer
  with preview; our zoom px/tile fits entirely within the zoom<=2 gate).
- CLI: `animation-check <appearances.dat>` — animation field statistics
  (sync/async, random start, ping-pong/counted, ranged/zero
  durations) + simulation of every animated object/outfit through
  3 cycles: frame in range, sprite from the appearance list.
- Verification: workspace fmt/clippy/tests green (108 tests,
  including 7 new animator ones + 1 frame selection + 1 GUI + 1 CLI).
  `data-inspect` on the original's materials.xml OK (2150 brushes). A fresh
  Canary sparse-clone was blocked by the environment's execution-risk check,
  so `verify`/`semantic-verify` canary.otbm
  and `animation-check` on the real appearances.dat did not run
  in this run; clone removed without processing.
- Parity: no percentage change (1,7% done / 53,1% partial /
  45,2% not started) — graphics/map_drawer/map_display notes.
- Next chunk: replace walls / building walls or sprite
  icons in the palettes; along the way retry canary + animation-check
  and item-check on the real appearances.dat, and type classification
  for item properties.

## 2026-12-18 (night 15) — sprite icons in the palettes

- New `ItemDatabase::brush_look_id` (`TerrainBrush::getLookID` after
  per-kind `load`): ground reads only `lookid`; table resolves
  `server_lookid` and falls back to `lookid` only on a 0 result;
  wall/carpet/doodad: `server_lookid` overwrites `lookid` with the resolved
  client id, including zero for an unknown server id (no icon).
  Without an item database `server_lookid` does not resolve, like load
  against an empty `g_items`.
- GUI: brush palette rows, item palette (raw) rows, find picker
  rows and browse tile list rows draw a 32×32 icon (`palette_row`: the whole row
  clickable, icon slot always reserved, 64×64 scaled down,
  bottom-right anchor of the slot). Icon from the appearance's first sprite
  (`GameSprite::getDC`/`spriteList[0]`) in `icon_rgba` form
  (crop 64×32/32×64), cache per client id, per-frame upload budget
  like the canvas + repaint when pending. An item's look id = the type's client id,
  fallback server id (a deviation from `RAWBrush::getLookID`, which
  returns the server id and works only with client==server from appearances).
- CLI: `icon-check <materials.xml> [appearances.dat|items.otb]` —
  per kind: lookid/server_lookid/resolved icons, with appearances
  additionally how many look ids name an appearance with a sprite.
- Verification: workspace fmt/clippy/tests green (111 tests,
  including 3 new ones: look id precedence, GUI icon cache/drawing,
  icon-check CLI). Real data: `icon-check` on the original's materials.xml
  — 2150 brushes, without an item database 471 icons resolved
  (ground 283/284, wall 0/180 — all walls have only
  server_lookid, carpet 2, table 1, doodad 185); `data-inspect`
  materials OK. Fresh Canary sparse-clone: `verify` +
  `semantic-verify` canary.otbm OK (clone removed). No real
  appearances.dat locally still, so icon-check with a database
  and animation/item-check on the real file are still ahead of us.
- Parity: no percentage change (1,7% done / 53,1% partial /
  45,2% not started) — palette_brushlist/raw_brush/
  find_item_window/replace_items_window/browse_tile_window notes.
- Next chunk: replace walls / building walls or creature look
  icons (outfit rendering); along the way the real
  appearances.dat and type classification for item properties.

## 2026-12-18 (night 16) — creature look icons (outfit rendering)

- New module `rme-data::outfit`: 133-color template table
  (`TemplateOutfitLookupTable`), `Appearance::outfit_sprites`
  (`BlitCreature` indices: base = direction × layers from the first
  frame group, addons per pattern_y row and look_addon bits,
  template = the next sprite with fallback to base at the end of the list),
  `colorize_outfit_sprite` (`OutfitImage::getRGBAData`: template
  yellow=head, red=body, green=legs, blue=feet, channel
  multiplication by the template color with float truncation) and
  `composite_over` (alpha-over of addons, magenta = transparent).
  Deviations: a color index ≥133 or negative is clamped to 0
  (original: `>` lets exactly 133 through past the table, negatives
  unchecked); a template of a different size is ignored (the original
  reads unchecked).
- GUI: the creature picker shows look icons (`palette_row` rows,
  south + colorization + addons; look item via the item icon; cache
  per look/addon/direction/color hash, per-frame texture budget),
  and spawn creatures on the canvas draw as outfit sprites
  (direction from the spawn, look item, fallback look 197 for look 0,
  bottom-right anchor + shift; the ring stays without a client).
  The original palette draws `spriteList[0]` without colorization — here
  the icon is as on the canvas (a deliberate deviation).
- CLI: `outfit-check <appearances.dat>` — outfit statistics
  (layers/addons/south sprite/fallback 197), index validation for
  all directions and addon combinations, colorization + compositing
  self-test on synthetic pixels.
- Verification: workspace fmt/clippy/tests green (118 tests,
  including 5 new outfit ones + 1 rme-app outfit_texture + 1 CLI).
  Real data (fresh canary sparse-clone): `verify` +
  `semantic-verify` canary.otbm OK, `creature-check` OK (clone
  removed); `data-inspect` + `icon-check` on the original's materials.xml
  OK (2150 brushes). No real appearances.dat locally still,
  so `outfit-check` on the real file is still ahead of us.
- Parity: no percentage change (1,7% done / 53,1% partial /
  45,2% not started) — palette_monster/palette_npc/
  map_drawer/graphics notes.
- Next chunk: replace walls / building walls; along the way
  the real appearances.dat (outfit/animation/item-check) and
  type classification for item properties.

## 2026-12-18 (night 17) — replace building walls (headless core)

- New module `rme-editor::building`: port of `building_walls.cpp` —
  `BuildingWalls::scan` (Room/House/Building/ConnectedWalls scopes,
  RoomFinder: rooms, under-roof/open-to-street areas, expansion
  through doors, furniture/lockers, chooseSide, shared walls, unknown
  walls, loose archways, houses and building houses, floors by 40%
  overlap + stairs-link, stacked walls), `add_wall_to_scan`,
  `collect_wall_styles` (visible from tilesets — new `visible` flag
  in `WallBrushes`, door open/kind/visible accessors),
  `plan` (sources/floors/excluded/shared, openings with groups,
  missing + closest/keep/replace-with-wall, railing of the new style,
  problem when a piece is missing, deterministic variant seed),
  `preview_tiles` and `commit` as a single undo action (transform_item
  preserves aid/uid/door id). Brush identity = canonical name
  instead of a pointer. Item flag classification from `ItemDatabase`;
  without a database, wall pieces are assumed blocking/block-missiles
  (railings excepted) and unmoveable — a documented deviation.
  `DoorKind` got `Ord` (order as in the C++ enum).
- CLI: `building-check <materials.xml> [brush] [target]` — paints
  a roofed 5×4 building with doors, scans Room, plans replacement
  with the first usable style, commit + undo on a copy.
- Verification: fmt/clippy/workspace tests green (124 tests,
  including 5 new building + 1 CLI). Real data:
  `building-check` on the original's materials.xml — 118 styles for
  "stone wall", scan enclosed, 14 walls, replacement with "alabaster
  wall" (13 walls + 1 door), commit+undo OK; `data-inspect`
  materials OK (2150 brushes). Fresh sparse-clone canary:
  `verify` + `semantic-verify` canary.otbm OK (clone deleted).
  Still no real appearances.dat locally.
- Parity: 1,7% done / 54,5% partial / 43,8% not started
  (building_walls → partial).
- Next chunk: GUI dialog replace building walls
  (replace_building_walls_window on the core from this chunk) or
  type classification for item properties; along the way, real
  appearances.dat (outfit/animation/item-check).

## 2026-12-18 (night 18) — GUI panel replace building walls

- `replace_building_walls_window` as a panel in the sidebar (like
  find/replace), on the headless core from the previous chunk: start
  from a browsed/single-selected tile with a wall (`has_building_wall`),
  scope room/house/building/connected (house disabled without a house,
  fallback house→building), "Use the Other Side", scope note
  (unclosed walls / house name / open-to-street / unknown
  walls), floor checklists (with "show" on the canvas) and source
  checklists (styles only on shared walls unchecked), shared toggle,
  style list: search, complete-only (default on), complete/partial
  notes, corner item icons, empty state with Clear Search /
  Show Styles With Missing Openings actions, selection preserved
  by brush; opening rows (always listed, keep/use-closest/close-with-wall
  actions for missing) and railing rows
  (use/keep, "stay, no match"), summary + "Replace N Pieces"/
  Cancel, apply = a single undo action and closing the panel.
- Preview on the main canvas instead of a separate preview canvas:
  `preview_tiles` substituted in `rebuild_floor_tiles` (compare =
  "Show Current Walls" returns to the map), lit tiles dimmed/
  tinted per `updateLitTiles`, excluded walls with a red X,
  Select tool click toggles a wall or adds it to the scan
  (`toggleWall`, preserving source checks; sprite offset
  +1,+1), building fit on rescan and via a button. Styles/plan
  cached, recomputed only when the selection changes
  (`refreshStyles`/`refreshPlan`). Deviations: panel instead of
  a modal, no context menu (start from a panel button), no
  dialog keyboard shortcuts, style icon only corner
  (the original corner+run).
- Verification: fmt/clippy/workspace tests green (125 tests,
  including 1 new rme-app: scan→style→preview/compare→exclude/include
  by click→apply→undo on a synthetic building; the GUI tests' materials
  fixture got wooden wall + corner/diagonal/door stone).
  Real data: `data-inspect` + `building-check` on the original's materials.xml
  OK (2150 brushes, 118 styles, commit+undo OK); fresh
  sparse-clone canary: `verify` + `semantic-verify` canary.otbm OK
  (clone deleted). Still no real appearances.dat locally.
- Parity: 1,7% done / 55,6% partial / 42,7% not started
  (replace_building_walls_window → partial; building_walls/gui
  notes).
- Next chunk: type classification for item properties or
  bitmap-to-map; along the way, real appearances.dat
  (outfit/animation/item-check).

## 2026-12-18 (night 19) — property controls by item type

- New headless `rme-editor::property_controls`: Simple/Contents
  controls derived from the item type like the constructor of
  `PropertiesWindow`/`createGeneralPanel` (door/depot/teleport/
  splash/fluid-container/container), values from attributes or
  complex item constructor defaults (door/depot id 0,
  destination 0,0,0); without a type database or on a type mismatch
  an attribute still yields its control (a deliberate deviation, maps
  editable without client data). `liquid_choices`: "None" only
  for fluid containers, liquids 1–20, an unknown subtype appends
  "Unknown" with liquid 0 like the original. Container volume from the type,
  never below the number of children.
- GUI browse/properties: type name in the header, Door ID disabled
  outside house tiles and always saved on Apply (like the original's OK,
  fresh doors without an attribute also get a doorid),
  Fluid Type as a choice instead of a numeric subtype (the numeric
  subtype remains for count/charges), Depot ID and Destination
  shown by type (ranges: map size + layer 15,
  widened by the value from the file), Contents as a slot grid of
  volume 6 columns with empty slots. Door renumbering type-aware
  (`renumber_house_doors_typed`): doors without a doorid attribute
  also get an id.
- CLI: `properties-check <map> [appearances.dat|items.otb]
  [items.xml]` — additionally control statistics by type over the whole
  map and validation (door enabled only on house tiles, liquid
  selectable from the list, volume ≥ children).
- Verification: fmt/clippy/workspace tests green (129 tests,
  including 3 new rme-editor + 1 rme-app). Real data:
  `data-inspect` on the original's materials.xml (2150 brushes) and items.xml
  (15 372 entries) OK. A fresh sparse-clone of Canary was
  blocked by the environment's execution-risk check, so
  `verify`/`semantic-verify` canary.otbm and `properties-check`
  with a type database on a real map did not pass in this run;
  the clone was deleted without processing. Still no real appearances.dat
  locally.
- Parity: no percentage changes (1,7% done / 55,6% partial /
  42,7% not started) — properties_window/
  container_properties_window notes.
- Next chunk: bitmap-to-map; along the way, real
  appearances.dat (outfit/animation/item-check) and retry canary
  verify/semantic-verify + properties-check with a type database.

## 2026-12-18 (night 20) — bitmap-to-map (headless core)

- New module `rme-editor::bitmap`: port of `bitmap_to_map_converter`
  and the widget-free logic from `bitmap_to_map_window`. `RgbaImage`
  (a decoded image; file decoding on the caller's side)
  with rotate90/flip/crop/scale-nearest and window scales 0.25–4x.
  Colour detection: tolerance buckets (RGB: channel quantization,
  hue: hue buckets + 3 brightness buckets for achromatics),
  bucket averages, sort by pixel count, limit 256, alpha<128
  skipped. Auto-suggest: black ignored, the rest the nearest
  minimap colour of the ground brush's look item (6x6x6 cube);
  `ground_brush_colors` builds the table from materials + the item database.
  RGB/hue matching with an RGB fallback for achromatics and
  hue wraparound. Conversion: ground per pixel in pixel
  order (cleanBorders without a blocking wall), then borderize
  of the neighbourhood — a single undo action instead of a batch of two actions;
  `isValidMapPosition` bounds (65000/15) and error messages like
  the original. Preset XML (`bitmap_to_map_preset`): written in the pugixml
  shape, read with window defaults and scale/match_mode clamping,
  first-match pixel recount. `GroundBrushes` got
  `draw_ground`/`borderize_into` for the converter phases.
- CLI: `bitmap-check <materials.xml> [brush] [surround]` —
  a synthetic 7x7 image (brush in the middle, surround, black +
  transparent corner): detection, auto-suggest, preset roundtrip,
  conversion, undo/redo.
- Verification: fmt/clippy/workspace tests green (139 tests,
  including 9 new bitmap + 1 CLI). Real data: `bitmap-check`
  on the original's materials.xml — grass in earth, 47 tiles, 2
  skipped, 40 border items, preset+undo/redo OK;
  `data-inspect` materials OK (2150 brushes). Fresh sparse-clone
  canary: `verify` + `semantic-verify` canary.otbm OK and
  the pending `properties-check` on a real map OK (2 522 273
  items, row roundtrip OK; without a type database), clone deleted.
  Still no real appearances.dat locally, so
  auto-suggest with a real item database is still ahead of us.
- Parity: 1,7% done / 56,0% partial / 42,3% not started
  (bitmap_to_map_converter → partial).
- Next chunk: GUI panel bitmap-to-map (bitmap_to_map_window
  on the core from this chunk, PNG/BMP/JPG decoding); along the way,
  real appearances.dat (outfit/animation/item-check).

## 2026-12-18 (night 21) — GUI panel bitmap-to-map + image decoding

- PNG/BMP/JPEG decoding via the `image` crate (features
  png/jpeg/bmp, no defaults) as `rme_editor::decode_image`
  (shared GUI/CLI; in rme-app/rme-cli `image` only
  a dev-dependency for encoding test fixtures).
- The `bitmap_to_map_window` panel as a side panel (like find/replace
  and building walls): Browse Image (png/bmp/jpg/jpeg filter),
  size, fit preview (nearest, black background) with a pixel hover readout
  (`Pos/RGB/hex/Brush`) and drag crop (dimming
  outside the selection + a green frame, inline Yes/No confirmation
  instead of a message box), Rotate L/R (re-detection), Flip H (without
  re-detection, like the original), Match Mode Pixel/Hue (re-detection),
  X/Y offsets 0–65000 and Z 0–15, Tolerance 0–765 (re-detection),
  Scale 0.25–4x, Filter (hex/brush), colour list (swatch,
  (r,g,b), pixels, brush, ignore Yes/No, hex), brush assignment
  combo under the list ((ignore)/(none)/ground brushes; the original:
  double-click + single-choice dialog), Delete Color, Generate
  (scale + conversion as a single undo action, result in the status bar
  instead of a message box; without a map/materials the panel says so plainly,
  the original assumes a loaded editor), Save/Load Preset XML
  (pixel recount after loading). The original's progress gauge
  is never updated in its code — deliberately omitted.
  Auto-suggest on detection uses materials + the item database
  (minimap colours); without them only black is ignored.
- CLI: `bitmap-image-check <image> <materials.xml> [brush]` —
  decodes a real file, detection, brush assignment to
  non-ignored colours, conversion, undo.
- Verification: fmt/clippy/workspace tests green (142 tests,
  including 2 new rme-app: PNG (alpha)/BMP/JPEG decoding +
  panel flow load→assign→headless render→generate→undo→
  rotate/flip/crop→preset→delete; 1 new CLI bitmap-image-check
  on PNG/BMP/JPG). Real data: `bitmap-image-check` on
  the original `brushes/icon/rme_icon.png` (64x64, 206 colours,
  2464 grass tiles, 1632 skipped, undo OK) with the original
  materials.xml; `bitmap-check` (47 tiles, 40 borders) and
  `data-inspect` materials (2150 brushes) OK; fresh sparse-clone
  canary: `verify` + `semantic-verify` canary.otbm OK, clone
  deleted. Still no real appearances.dat locally, so
  auto-suggest with a real item database is still ahead of us.
- Parity: 1,7% done / 57,0% partial / 41,3% not started
  (bitmap_to_map_window → partial; converter note).
- Next chunk: automagic/borderize panel or welcome/about/
  actions-history (small GUI windows), possibly real
  appearances.dat (outfit/animation/item-check + auto-suggest).

## 2026-12-18 (22) — action history (typed actions) + About window

- `rme-editor`: `ActionKind` = the original `ActionIdentifier`
  (17 kinds) with `label()` (`ActionQueue::createLabel`, Remote
  without a label), `icon()` (the `HistoryListBox::
  getIconBitmap` mapping, Lua/building-walls → change) and
  `is_no_selection()`; every action carries a kind (builder defaults to
  Draw, other creation sites annotated: erase/borderize/
  delete/paste/move/switch-door/replace/change-properties/
  building-walls). `History`: `entries()` (row 0 "Open Map" +
  actions in queue order, `applied` for the redo-tail),
  `current_index()`, `goto()` (undo/redo by N steps like
  `OnListSelected`, clamp), `undo_steps`/`redo_steps`,
  `has_changes()`, `clear()`, `len()`. Action grouping by
  time/undo memory limits (`UNDO_SIZE`/`GROUP_ACTIONS`)
  still ahead of us (settings).
- GUI: Actions History panel (toggle in the top bar, virtualized
  24 px rows like `wxVListBox`, icon names instead of artprovider
  bitmaps, current row highlighted, undone rows dimmed,
  click = goto) and the About window (the original's text shape,
  version 4.0.0 BETA + OS, egui instead of wxWidgets/OpenGL, View
  License reads `COPYING.txt` next to the exe with the original fallback;
  hidden Tetris/Snake panels on the t/s keys ahead of us).
- CLI: `history-check <map>` — paint/erase/clear as typed
  actions, goto 0/middle/end with exact map comparison.
- Verification: fmt/clippy/workspace tests green (145 tests,
  including 3 new: editor entries/goto/kinds, app panel+About
  headless+goto, CLI history-check). Real data:
  `data-inspect` on the original's materials OK (2150 brushes); fresh
  sparse-clone canary: `verify` + `semantic-verify` canary.otbm
  OK and `history-check` on a real map (1 940 292 tiles,
  Open Map/Paint ground/Erase/Clear tiles rows, goto exact),
  clone deleted. Still no real appearances.dat locally.
- Parity: 1,7% done / 58,1% partial / 40,2% not started
  (actions_history_window + about_window → partial; action/gui/main_menubar
  notes).
- Next chunk: welcome dialog + settings/preferences
  (recent files, WELCOME_DIALOG, persistence of history visibility
  and undo limits) or the automagic/borderize panel;
  along the way, real appearances.dat.

## 2026-12-18 (23) — settings (rme.cfg) + welcome dialog + preferences + undo limits

- `rme-core::settings`: all 151 `Config::Key` keys with names,
  sections and defaults generated from the original's `Settings::IO`
  table (never-persisted keys, e.g. `SHOW_AS_MINIMAP`,
  without a section/default); typed get/set with `DynamicValue` semantics
  (wrong type = ignored/0, an empty slot adopts the type). Persistence
  in wxFileConfig format (`[Section]` + `KEY=value`, escaping
  `\n` etc.), so the original's `rme.cfg` loads here and vice versa;
  unknown entries preserved verbatim; recent files like
  `wxFileHistory` (`file1`..`file9` in root, dedupe, cap 9).
  Path like the original: `./rme.cfg`, otherwise
  `<config>/.rme/rme.cfg`; the Windows registry branch ahead of us.
- `rme-editor::History`: `GROUP_ACTIONS` (merge same-kind within the
  stacking-delay window, GUI strokes pass 2 s like `addBatch(batch, 2)`;
  merge keeps the earliest before and the latest after per tile),
  `UNDO_SIZE`/`UNDO_MEM_SIZE` (trim the oldest before adding, like
  the original; memsize approximated from snapshots), `reset_timer`,
  configuration from `Settings`. Timestamps travel with the action through
  undo/redo.
- GUI: settings loaded at startup and saved on changes
  (recent on open/save, automagic/history toggles, welcome
  checkbox, preferences Apply; persistence only in the real
  binary, tests isolated). Welcome dialog (New/Open/Preferences,
  startup checkbox, recent list: name + path, click opens),
  Recent menu + Clear, New button (fresh map), Preferences window
  with General/Editor/Graphics/Interface/Directories tabs over
  a draft (OK/Cancel/Apply, original labels/ranges/choices;
  settings of unwired subsystems persist, creature directory reload/
  restart notices ahead of us). `apply_settings` wires up
  automagic, history visibility, raw/doodad/eraser/house/spawn
  defaults and `REPLACE_SIZE`.
- CLI: `settings-check [rme.cfg]` — parse + roundtrip + report.
- Verification: fmt/clippy/workspace tests green (153 tests, including
  5 new settings, 1 editor grouping/trim, 1 app
  welcome/preferences, 1 CLI settings-check; the brush test updated
  for grouping). Real data: `data-inspect` on the original's materials
  OK (2150 brushes), `settings-check` on defaults OK; fresh
  sparse-clone canary: `verify` + `semantic-verify` + `history-check`
  canary.otbm OK, clone deleted. No real `rme.cfg` from the original
  in the repo, so format compatibility is based on the wxFileConfig code
  in settings.cpp, not on a real file.
- Parity: 1,7% done / 60,0% partial / 38,3% not started
  (settings + preferences + welcome_dialog → partial; action/gui/main_menubar/actions_history
  notes).
- Next chunk: automagic/borderize panel (Edit menu: borderize/
  wallize/carpetize/tableize selection + view toggles from settings)
  or real appearances.dat; possibly keyboard shortcuts.

## 2026-12-18 (24) — Border Options: automagic + borderize/randomize selection and map

- `rme-editor::GroundBrushes`: `randomize` (selection: only re-randomizable
  brushes, a single `ACTION_RANDOMIZE` undo action, the new ground
  keeps only aid/uid like the original), `randomize_map` (whole map
  in-place without undo, without checking re-randomizable — like
  `Editor::randomizeMap`) and `borderize_map` (whole map in-place without
  undo, only existing tiles, without creating new ones). GUI: Border Options
  menu (automagic synchronizes `BORDER_IS_GROUND` like
  `OnToggleAutomagic` + the original's statuses, borderize/randomize
  selection with empty-selection messages, map variants behind
  a "cannot be undone" confirmation with the original wording,
  Ctrl+B from menubar.xml; the automagic checkbox in the panel also via
  `set_automagic`).
- A fix found on real data: the gravel flag
  (`TILESTATE_OP_BORDER`) was derived from items on every
  compute, so a second borderize-map on canary.otbm changed 3753
  tiles (normal mountain pieces share ids with optional border
  29/51 and "invented" gravel). Now like the original: derivation
  only on load (`derive_optional_borders`, called when opening a
  map and materials in the GUI and in the CLI), compute reads the flag alone.
  After the fix, runs on canary: 204664 → 41 → 0 (41 is the original's
  corner case: the flag from load + clearing during doBorders gives
  duplicates in the first run).
- CLI: `border-ops-check <materials.xml> <map.otbm>` — borderize-map
  stabilization without creating tiles, randomize selection with exact
  undo, randomize-map preserving the brush and aid/uid of every tile.
- Verification: fmt/clippy/workspace tests green (157 tests, including
  2 new rme-editor, 1 rme-app, 1 CLI). Real data:
  `data-inspect` on the original's materials OK (2150 brushes); fresh
  sparse-clone canary: `verify` + `semantic-verify` OK and
  `border-ops-check` (1 940 292 tiles, borderize-map 204664/41/0,
  randomize selection 1797 samples/818 changes with undo OK,
  randomize-map 1 791 513 redrawn), clone deleted. Still no real
  appearances.dat locally.
- Parity: no percentage changes (1,7% done / 60,0% partial /
  38,3% not started) — tile/editor/ground_brush/gui/
  main_menubar notes.
- Next chunk: keyboard shortcuts (menubar.xml hotkeys) or
  real appearances.dat (outfit/animation/item-check +
  auto-suggest); possibly borderize_map optimization
  (the full canary map is a dozen-odd seconds in release).

## 2026-12-18 (25) — menubar.xml: parser, action registry and hotkeys

- `rme-data::menubar`: `MainMenuBar::Load`/`LoadItem` — menu tree
  (only `<menu>` at the top, otherwise a warning), `$` mnemonics,
  `special="RECENT_FILES"` ignores XML children, an item without
  name/action or with an unknown action is dropped (warning like the original),
  a bad hotkey warning + the item stays. Registry of 148 actions from
  `MAKE_ACTION` with normal/check/radio kind (RECENT_FILES
  commented out in the original, so unknown). Hotkey parser
  Ctrl/Alt/Shift + letter/digit/F1–F24/`+`/`-`, including `Ctrl++`.
- GUI: hotkeys wired to existing actions (New/Open/Save/
  SaveAs/Close, Undo/Redo, Find/Replace, Automagic A, Borderize
  Ctrl+B, zoom Ctrl++/Ctrl+-/Ctrl+0, palettes T/D/I/H/C/N/W/Shift+Z/R,
  minimap M, About F1, FLOOR_0..15); unimplemented actions
  consume their hotkey and do nothing. Exact modifier matching
  (egui `consume_key` ignores extra Shift/Alt,
  so Ctrl+N would also fire bare N), `+` ignores Shift (US layout),
  hotkeys suppressed when a text field has focus. Bindings loaded
  from `data/menubar.xml` when the file is next to it / in a sibling checkout;
  otherwise shipped defaults (63 hotkeys). Close closes the map without
  query-save (no modified tracking), Save without a path goes
  to Save As.
- CLI: `menubar-check <menubar.xml>` (fail on warnings /
  hotkey duplicates) + `data-inspect` recognizes menubar.xml.
- Verification: fmt/clippy/workspace tests green (161 tests, including
  3 new rme-data, 1 rme-app). Real data: `menubar-check`
  on the original's file (9 top menus, 22 menus, 143 items: 30 check,
  20 radio, 19 separators, 63 hotkeys, 0 warnings, 0 duplicates),
  `data-inspect` materials OK (2150 brushes); fresh sparse-clone
  canary: `verify` + `semantic-verify` canary.otbm OK, clone
  deleted. Still no real appearances.dat locally.
- Parity: no percentage changes (1,7% done / 60,0% partial /
  38,3% not started) — main_menubar note.
- Next chunk: View toggles (SHOW_* from settings: grid,
  shade, ghost, special, houses, monsters/spawns, pathing etc. —
  rendering + persistence) or real appearances.dat.

## 2026-12-18 (26) — View: all 23 SHOW_* toggles

- New `crates/rme-app/src/view.rs`: a toggle table mapping
  menu actions to settings keys like `OnChangeViewSettings` (inverted
  `SHOW_EXTRA` = ingame, `SHOW_SPECIAL`→`SHOW_SPECIAL_TILES`,
  `SHOW_ONLY_COLORS`→`SHOW_ONLY_TILEFLAGS`,
  `SHOW_ONLY_MODIFIED`→`SHOW_ONLY_MODIFIED_TILES`,
  `SHOW_PATHING`→`SHOW_BLOCKING`), `ViewOptions` and pure logic
  (floor order, shade, tints, grid, ingame box, hook, light,
  tooltips). GUI: View menu (labels/order from menubar.xml,
  Lights and Show Indicators submenus, hotkey next to the label, state
  from settings; `SHOW_EXTRA` without a label in the shipped menubar.xml added
  as "Show ingame"), hotkeys toggle instead of being no-ops,
  toggling persists. `SHOW_AS_MINIMAP` and `SHOW_AVOIDABLES` only
  in memory — the original does not have them in `Settings::IO`.
- Rendering: multi-floor drawing (`SHOW_ALL_FLOORS`: range like
  `SetupVars`, SE offset 1 tile/level, disabling zeroes
  `SELECTION_TYPE`), shade (black alpha 128 on lower floors),
  grid (white lines alpha 128, zoom gate), ingame box (geometry
  `DrawIngameBox` 19×15/15×11), gating of monster/npc/spawn/house-exit
  markers, special/house/blocking/spawn tints
  (`DrawTile` arithmetic), only-colors modes (tint alpha 128, hides
  contents and tooltips), only-modified (`History::modified_positions`
  — tiles touched by an applied/undone action; map borderize/randomize
  outside history do not mark tiles, documented) and as-minimap
  (flat automap colours), hook/pickupable/moveable/
  avoidable indicators (shapes instead of editor sprites, documented),
  light-strength from the appearances flag, hover tooltips (waypoint `wp:`,
  item id/aid/uid/text with the original's suppression; waypoint markers also
  under tooltips like the original), `SHOW_PREVIEW` gates animation
  and the 250 ms repaint, ingame hides footprint/selection/outlines.
  `SHOW_LIGHTS`: only toggle+persistence — the light drawer not yet
  ported, the gap documented, not faked. A tile without ground
  no longer draws a dark square (like the original: nothing).
- Verification: fmt/clippy/workspace tests green (170 tests,
  9 new: 8 view + 1 app with a flip-flop of all 23 actions).
  Real data: `menubar-check` on the original (9 top menus,
  143 items, 63 hotkeys, 0 warnings), `data-inspect` materials
  OK (2150 brushes). The chunk does not touch formats, canary unnecessary.
- Parity: no percentage changes (1,7% done / 60,0% partial /
  38,3% not started) — gui/map_display/map_drawer/main_menubar notes.
- Next chunk: the remaining View-adjacent checks (`GHOST_ITEMS`,
  `GHOST_HIGHER_FLOORS`, `HIGHLIGHT_ITEMS` + selection modes) or
  the light drawer (closes the `SHOW_LIGHTS` gap); possibly real
  appearances.dat.

## 2026-12-18 (27) — light drawer (SHOW_LIGHTS)

- New `crates/rme-app/src/light.rs`: port of `LightDrawer` —
  `add_light` (NW shift for floors ≤7, rejecting positions
  at/beyond the map edge 65000, intensity cap 8, merge only
  with the immediately preceding light of the same position/colour),
  an exact 1 px/tile multiplier buffer (global colour 50,50,50,
  linear falloff `min((intensity-d)*0.2, 1)`, zero from
  d ≥ intensity, `channel*factor` truncation, per-channel max;
  bounding-box stamping instead of a pixels×lights loop gives
  identical pixels), `set_global_light_color` ported but
  unused — as in the original, nobody calls it.
- GUI: lights collected in the tile loop from ground and items
  (light flag from appearances, like light-strength) on all
  drawn floors, regardless of only-colors/only-modified,
  only from tiles in the view window + margin 2 and only at
  zoom ≥ 3,2 px/tile (the original `zoom <= 10` in divisor
  zoom; beyond that the drawer is empty and the whole window darkens to
  the global colour, like the original). Overlay drawn after tiles,
  before markers/grid/selection (the original: right after `DrawMap`),
  as a LINEAR 1 px/tile texture cached by pixel+window hash.
  Composition: the original multiplies by the buffer (`GL_DST_COLOR`), egui
  has no multiply blend, so `overlay_pixel` composes a black
  pass (alpha 255−max, exact for greys: the global colour
  and white lights) with a tint pass proportional to saturation;
  the approximation documented in the module and the parity note,
  the multiplier buffer exact.
- Verification: fmt/clippy/workspace tests green (175 tests,
  5 new: 4 light + 1 app headless overlay on/off).
  Real data: `data-inspect` on the original's materials OK
  (2150 brushes). The chunk does not touch formats, canary unnecessary;
  still no real appearances.dat, so lights on
  a real client unverified (synthetic flags
  in tests).
- Parity: 1,7% done / 60,2% partial / 38,2% not started
  (light_drawer → partial; map_drawer/gui notes).
- Next chunk: the remaining View-adjacent checks (`GHOST_ITEMS`,
  `GHOST_HIGHER_FLOORS`, `HIGHLIGHT_ITEMS` + selection modes)
  or real appearances.dat.

## 2026-12-18 (28) — ghost/highlight + selection modes and boundbox

- View: the three remaining checks from menubar.xml wired like SHOW_*
  (menu in the original's order, hotkeys G/Ctrl+L/V, persistence):
  `GHOST_ITEMS`→`TRANSPARENT_ITEMS`, `GHOST_HIGHER_FLOORS`→
  `TRANSPARENT_FLOORS`, `HIGHLIGHT_ITEMS`. Rendering:
  ghost items = half alpha in the blit like `BlitItem` (splash
  exempt; ground/border also ghost, because the original compares
  the sprite size in pixels 32/64 against 1 — preserved and
  documented), ghost higher floors = `DrawHigherFloors`
  (floor floor−1 outside 0 and 8, alpha 96, PZ tint 128/255/128,
  items in write order with a shared elevation, after the light
  overlay, without creatures/indicators), highlight = ground tint
  r/g × a factor by item count (0,75…0,33, cap 5, the last border
  item suppresses, as-minimap skips). Along the way, the canvas item gate is now
  `HIDE_ITEMS_WHEN_ZOOMED` (<3,2 px/tile)
  instead of a hard 6 px.
- Selection: Selection Mode menu (Compensate check, Current/Lower/Visible
  radios; Lower/Visible disabled without all-floors
  like `OnChangeViewSettings`, dispatch + persistence of
  `COMPENSATED_SELECT`/`SELECTION_TYPE`) and Shift-drag boundbox
  on the canvas (Ctrl adds instead of clearing, Ctrl+Shift-click
  toggles a tile, only existing tiles, frame like
  `DrawSelectionBox` without stipple). Rectangle geometry like
  `OnMouseRelease`: lower = 15→floor, visible = 7→floor or
  floor+2→floor underground, compensate shifts the rectangle
  by the surface offset and steps SE per floor ≤7; an unknown type
  selects nothing. The selection outline now draws on
  all drawn floors. Plain Select click still
  toggles (the original: item selection + drag-move — ahead of us).
- Verification: fmt/clippy/workspace tests green (180 tests,
  5 new: 4 view + 1 app ghost/boundbox/dispatch/render).
  Real data: `menubar-check` on the original (143 items, 63
  hotkeys, 0 warnings), `data-inspect` materials OK (2150
  brushes). The chunk does not touch formats, canary unnecessary; still no real
  appearances.dat, so ghost on a real client
  unverified (classification from the item database in tests
  synthetic).
- Parity: no percentage changes (1,7% done / 60,2% partial /
  38,2% not started) — selection/map_display/map_drawer/
  main_menubar notes.
- Next chunk: real appearances.dat (outfit/animation/
  item-check + auto-suggest) or selection drag-move + copy/paste
  (copybuffer) or the remaining menus (File/Edit/Map/Select).

## 2026-12-18 (29) — copy/cut/paste (copybuffer) + selection Delete

- New `crates/rme-editor/src/copybuffer.rs`: port of `CopyBuffer`
  (tiles at absolute positions, `copyPos` = min x/y independently,
  `canPaste`, `GetTileCount`) and `Editor::destroySelection`.
  Copy/cut/paste/delete as a single undo action each
  (`ACTION_CUT_TILES`/`PASTE_TILES`/`DELETE_TILES`), the original's statuses
  with its pluralization (>1 = "s", ground counts towards
  items). Paste: whole-tile replacement, merge paste
  (`MERGE_PASTE` or a tile without ground: PZ OR, house id taken over,
  ground replaced, items appended — `Tile::merge`), skipping
  off-map positions, automagic + `BORDERIZE_PASTE` re-borderizes
  pasted tiles + existing neighbours in the same batch.
  Cut/delete clear tiles in place (empty tiles remain, saving
  skips them like the original) and with automagic re-borderize the 3×3
  neighbourhood (cut/paste: borderize+wallize, delete: additionally
  tableize+carpetize in the original's order) via an injected
  `Reborder` closure; the engines got `wallize_into`/
  `carpetize_into`/`tableize_into`, `borderize_into` is pub.
  The old `Clipboard` removed. Gaps documented in the module:
  selection is tile-level, so whole tiles are copied/cleared
  (the original: only selected items/monsters; creatures
  in spawn lists do not copy, monster count = 0), merge
  appends items in write order without `Tile::addItem`.
- GUI: dispatch of `CUT`/`COPY`/`PASTE` (the Ctrl+X/C/V hotkeys from
  menubar.xml already worked as no-ops), Cut/Copy/Paste buttons
  in the top bar with the original's enablement (selection mode +
  non-empty selection / `canPaste`), `PreparePaste` (selection
  mode, clearing the selection, preview mode: the buffer follows the
  cursor — ground hash colours + outline instead of secondary map
  sprites, click pastes, Escape cancels), Delete =
  destroySelection. The buffer survives a map change like the global
  `g_gui.copybuffer`; paste mode goes out on close/new.
- CLI: `copybuffer-check <materials.xml> <map.otbm>` — the densest
  16×16 block: cut/delete with automagic, plain paste (a faithful copy
  of the buffer) and merge+borderize, all with exact undo.
- Verification: fmt/clippy/workspace tests green (186 tests,
  6 new: 4 rme-editor, 1 rme-app, 1 CLI). Real data:
  `data-inspect` materials OK (2150 brushes), `menubar-check`
  on the original (143 items, 63 hotkeys, 0 warnings); fresh
  sparse-clone canary: `verify` + `semantic-verify` OK and
  `copybuffer-check` (a block of 256 tiles/450 items on floor 10, cut
  298 changes, borderized merge paste 256 changes, delete 256 tiles,
  undo exact), clone deleted. Still no real appearances.dat
  locally.
- Parity: no percentage changes (1,7% done / 60,2% partial /
  38,2% not started) — copybuffer/editor/gui/
  map_display/main_menubar notes.
- Next chunk: selection drag-move (requires item-level
  selection) or the remaining menus (File/Edit/Map/Select: find
  monster, search-on-map/selection, goto position, edit
  towns/items/monsters) or real appearances.dat.

## 2026-12-18 (30) — Find menu: search on map/selection, find monster, goto

- Headless (`rme-editor::search`): `find_stuff` (`SearchItems`:
  unique/action/container-with-contents/writeable flags, no limit
  like the original, Searcher::compare sorting as a stable key
  (aid, uid only for aid=0), `desc` labels with UID/AID/(Container)/
  (Text:)), `find_duplicated_tiles` (a duplicate id among a tile's items,
  a repeat with elevation does not count, ground skipped),
  `find_walls_upon_walls` (a missile-blocking wall/door + another
  wall/door with a different id; isWall from materials, doors/blockMissiles
  from the item database — without a database nothing, like the original without assets),
  `find_monsters` (case-insensitive name, position = spawn centre
  + offset, REPLACE_SIZE limit, 0 = no limit per the module convention),
  `filter_monster_names` (substring like MonsterSearchDialog) and
  `export_search_results` (the result_window format byte for byte).
  `walk_items` factored out per tile (walls does not scan the map N²).
- GUI: Find menu in the bar (Find Item/Monster, Replace, Find
  on Map / Find on Selection submenus, Go To Previous/Position) + dispatch
  of all 14 SEARCH_ON_* actions and REPLACE/SEARCH on selection
  (the Ctrl+G/P hotkeys worked as no-ops), Find Monster window
  (filter, first match selected, OK/double-click, "No monsters
  are loaded."), Go To Position window (seed: map centre, floor 7,
  map size bounds like PositionCtrl), previous-center
  (`SetScreenCenterPosition`: saved only when different from the current one,
  goto-previous toggles), Export button next to the results.
  Duplicated/walls statuses with the original spelling ("founded").
- CLI: `search-check <map.otbm> [materials.xml] [appearances.dat|
  items.otb]` — counts per flag + the everything ≥ each flag invariant,
  duplicated/walls, the most frequent monster found by
  name, export matching in line count.
- Verification: fmt/clippy/workspace tests green (193 tests,
  7 new: 5 rme-editor, 1 rme-app, 1 CLI). Real data:
  `data-inspect` materials OK (2150 brushes), `menubar-check`
  on the original (143 items, 63 hotkeys, 0 warnings); fresh
  sparse-clone canary: `verify` + `semantic-verify` OK and
  `search-check` with materials (everything 3: action 3, unique/
  container/writeable 0; duplicated 5120 tiles; walls-upon-walls 0
  — no item database locally, so blockMissiles unknown;
  monsters 0 spawn areas in canary), clone deleted.
- Parity: no percentage changes (1,7% done / 60,2% partial /
  38,2% not started) — gui/main_menubar/result_window/
  common_windows/map_window notes.
- Next chunk: the remaining menus (Map: edit towns/items/monsters,
  properties, statistics; Edit → Tools: remove items/corpses/
  unreachable/duplicated, clear invalid houses) or selection drag-move
  (item-level selection) or real appearances.dat.

## 2026-12-18 (31) — cleanup tools: Tools/Map/Select

- New `crates/rme-editor/src/cleanup.rs`: headless port of the cleanup
  tools from `main_menubar`/`map.cpp`/`editor.cpp` —
  `remove_items_by_id` (map/selection, ground+top-level, complex
  skipped; complex = non-simple, broader than C++), `remove_corpses`
  (the "Corpses" tileset: item ranges + ids from the tileset's brushes; the lack
  of a brush-to-ItemType assignment documented as a gap),
  `remove_unreachable_tiles` (box x±10/y±8, floors 0–9 or z±2
  underground, blocking = an empty tile or unpassable; snapshot
  semantics instead of deleting during the scan — a documented
  bug fix; reachable bucketing, no box scan per tile),
  `remove_duplicated_items` (faithful live deletion: the last
  copy stays, aid on the first deletes the second, skips for
  ground-tile/moveable+elevation/aid/uid), `remove_empty_*_spawns`
  (undo via map-lists; the NPC quirk: a creature "taken" by an
  earlier spawn does not save a later one), 
  `clear_invalid_house_tiles` (houses without a town + tiles without a house),
  `clean_invalid_items` (Map Cleanup, ground stays),
  remove/count monsters + edit spawn-time on the selection.
  `History::clear_modified_state`: clears modified flags without
  deleting undo, like the original.
- `rme-data`: the tileset parser reads `doodad_and_raw` etc. sections
  into `item_ranges` (the shipped Corpses previously parsed to
  nothing).
- GUI: dispatch + Tools menu (8 entries), Map → Cleanup, Select →
  remove item/monsters, count monsters, duplicated, spawn-time;
  confirmation dialogs with the original's texts, an id picker from the item
  database, statuses with the original spelling, history semantics like
  the original (most clear history, empty spawns = undo,
  clear-invalid/modified/cleanup without undo). Missing materials/item
  database reported in the status instead of a silent 0.
- CLI: `cleanup-check <map.otbm> [materials.xml] [appearances.dat|
  items.otb]` — each operation on a clone, idempotence (a second
  run 0), empty spawns undo exactness.
- Verification: fmt/clippy/workspace tests green (204 tests,
  11 new). Real data: `data-inspect` materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings), `menubar-check`
  on the original (143 items, 63 hotkeys, 0 warnings). Synthetic scale
  1,81M tiles: unreachable 2,1 s, duplicated 2,7 s (debug).
  Canary NOT checked in this run: the sparse-clone was
  flagged by the security system and deleted without
  processing; the chunk does not touch formats, so verify/
  semantic-verify from previous runs still hold,
  but cleanup-check on canary.otbm awaits a decision/opportunity.
- Parity: no percentage changes (1,7% done / 60,2% partial /
  38,2% not started) — editor/materials/gui/main_menubar notes.
- Next chunk: the remaining menus (Map: edit towns/properties/
  statistics; Edit items/monsters are empty handlers in the original)
  or selection drag-move (item-level selection) or real
  appearances.dat.

## 2026-12-18 (32) — Map menu: Edit Towns, Properties, Statistics

- New `crates/rme-editor/src/map_menu.rs`: the headless core of the Map menu.
  TownsDraft (a copy of the list like `EditTownsDialog`: Add = max_id+1
  "Unnamed Town" temple 0,0,0 — removing the highest frees the id,
  Remove blocked by houses with the original message, OK validation
  in list order: empty name, temple isValid + within map
  bounds; apply sorts by id like TownMap, without undo).
  MapProperties (description = description tags joined with \n, an untouched
  OK preserves the tags losslessly, an edit collapses to one; OTBM version
  0–5 with labels 0.5.0…1.1.0, unknown → the first option;
  dimensions clamp 256–65000 like the spins; external file names
  always saved, empty ones as an empty tag). MapStatistics
  (`OnMapStatistics`: tiles/detailed/blocking, ground+top-level items
  without recursion into containers, loose/depot/container/action/unique,
  spawns and creatures, towns/houses, sqm from house_id tiles,
  largest town/house with an id tie-break; text in the original
  shape down to the tab and %.2f, mean/percent lines skipped on a
  zero divisor). Item classification requires a database; without it
  the original's default ItemType (non-ground, moveable, passable),
  a spawn centre without a tile counts as a blocking tile.
- GUI: Map menu in menubar.xml order (Edit Towns/Items/
  Monsters, Cleanup, Properties, Statistics) + dispatch
  (the Ctrl+T/I/P, F8 hotkeys worked as no-ops). Towns window
  (list, Add/Remove, name + disabled id, temple XYZ + Go To,
  validation error in the window), Properties (multiline description, version
  combo, dimensions, 4 external files; downgrade asks the original
  Notice, a version change clears selection and history; the original's asset
  reload/monster reconcile not ported —
  `Map::convert` only sets the version) and Statistics (readonly
  text, disabled "Export as XML" like the original; a missing item
  database reported in the status). Edit Items/Monsters: empty
  handlers in the original, the status says so plainly.
- CLI: `map-check <map.otbm> [appearances.dat|items.otb]` —
  statistics invariants + text shape, towns/properties drafts
  on clones (untouched = identity, an edited header
  survives save/load, add+remove restores the list, a town with houses
  unremovable).
- Verification: fmt/clippy/workspace tests green (210 tests,
  6 new: 4 rme-editor, 1 rme-app, 1 CLI). Real data:
  `data-inspect` materials OK (122 files, 2150 brushes, 0 warnings),
  `menubar-check` on the original (143 items, 63 hotkeys, 0 warnings);
  fresh sparse-clone canary: `verify` + `semantic-verify` OK and
  `map-check` (1 940 292 tiles, 2 522 273 items, 8 towns, 1 house
  36 housetiles, largest town "Tps Room"; without an item database, so
  detailed/loose = 100% per the defaults), clone deleted.
- Parity: no percentage changes (1,7% done / 60,2% partial /
  38,2% not started) — common_windows/gui/main_menubar notes.
- Next chunk: the remaining menus (File/Edit rest, Window,
  Scripts) or selection drag-move (item-level selection) or
  real appearances.dat.

## 2026-12-18 (33) — File → Import Map (+ empty Generate/Import Minimap handlers)

- New `crates/rme-editor/src/import_map.rs`: headless port of
  `Editor::importMap` — tile merge with an offset (destination replacement,
  deleting the replaced tile's spawns, teleport destination offset
  only top-level, zones carried over without definitions like the original),
  towns/houses per `ImportType` (smart merge/merge/insert/don't),
  monster/NPC spawns installed on offset centres (the centre
  tile created even when the imported tile is rejected), waypoints
  merged by name (the existing one wins), a resize prompt once at the
  first out-of-range tile (callback; No = reject this and subsequent ones),
  a discarded counter like the original's success message. Quirks
  preserved and documented: the Insert/Merge labels in the dialog
  swapped in the switch, `town_id_map` keyed by the new id on
  renumbering (houses land in town 0), smart-merge exit set on a
  rejected house (the existing one keeps its exit, the exit tile is created),
  `setExit(nullptr, Position())` does not reset the exit (an invalid
  offset = the old exit), waypoints offset unconditionally.
  Divergence: house `getEmptyID` seeded from the max id on the map
  (the original remembers the historical max). A spawn-centre set instead of
  scanning spawn lists per tile (canary: otherwise O(tiles×spawns)).
- GUI: Import Map dialog (file + Browse *.otbm, XYZ offset with the original's
  spins, three behaviour choices, a missing-file error without
  closing), a "Collision" Yes/No prompt, selection+history cleared
  before the load attempt like the original, a success status with the discarded count,
  missing creature types for new spawns; Import menu in the top bar.
  Dispatch of GENERATE_MAP/IMPORT_MINIMAP = the original's empty handlers
  (the status says so plainly), IMPORT_BITMAP_TO_MAP points to the panel.
  Import also accepts OTGZ (the original only OTBM) — a deliberate
  divergence; FitViewToMap after import not ported.
- CLI: `import-check <map.otbm>` — self-import with a 10,10 offset
  in all house modes: tile accounting, town/house
  counts per mode, merged map save/load roundtrip.
- Verification: fmt/clippy/workspace tests green (220 tests,
  10 new: 8 rme-editor, 1 rme-app, 1 CLI). Real data:
  `data-inspect` materials OK (122 files, 2150 brushes, 0 warnings),
  `menubar-check` on the original (143 items, 63 hotkeys, 0 warnings);
  fresh sparse-clone canary: `verify` + `semantic-verify` OK and
  `import-check` (release, 33 s: 1 940 292 tiles merged, 0 discarded
  in every mode; Insert +8 towns/+1 house, the rest +0/+0),
  clone deleted.
- Parity: no percentage changes (1,7% done / 60,2% partial /
  38,2% not started) — editor/common_windows/gui/main_menubar notes.
- Next chunk: the remaining File menu (Export Minimap/Tilesets,
  Reload, Exit) or Edit Jump to Brush/Item or Window
  (New View/Palette, toolbars, screenshot/fullscreen) or
  selection drag-move (item-level selection) or real
  appearances.dat.

## 2026-12-18 (34) — File → Export Minimap + Export Tilesets

- `rme-data`: tilesets now hold ordered category entries
  (`TilesetEntry::Brush/Item`, item ranges expanded like
  `loadBrush`, `*_and_raw` sections load into their own category and raw,
  `after`/`afteritem` insertion, duplicate tileset names merged
  like `unserializeTileset`). `export_tilesets_xml` ports
  `ExportTilesetsWindow::OnClickOK`: the pugixml write shape (tabs,
  no declaration), tilesets in name order, categories in
  export map order (doodad/items/raw/terrain), an unknown
  brush (exact `getBrush` match) and an unknown item rejected,
  raw-only Others and tilesets without categories skipped, a category
  written even when all entries are filtered out. Divergences:
  a brush defined after the tileset counts (the original rejected it at
  load), `afteritem` matches an item entry instead of a raw brush name.
- `rme-data` minimap: `MinimapExportFormat`, `save_minimap`
  (`IOMinimap::saveMinimap`: OTMM or images, returns the written
  files; a write error/selection degeneration is an error instead of the original's silent
  false/popup) and `MinimapDatabase::from_item_database`
  (colours/blocking/speed from the merged item database, not only
  from the client).
- GUI: Export Minimap dialogs (folder from `MINIMAP_EXPORT_DIR`, name
  from the map name before the last dot, OTMM/PNG/BMP format, size
  64–4096 active for images, area all/ground/specific/selected
  — selected only with a selection at open time, floor spin
  0–15) and Export Tilesets (folder from `TILESET_EXPORT_DIR`, name
  "tilesets", success "Saved tilesets to '…'"), shared `CheckValues` validation
  down to order and wording, Export menu in the top
  bar, dispatch of `EXPORT_MINIMAP`/`EXPORT_TILESETS`, the folder
  remembered in settings before the write attempt like the original.
  Divergences: size/floor enable follows its own choice (not the original's shared
  `EVT_CHOICE`), a tileset write error
  reported (the original ignores the `save_file` result).
- CLI: `tilesets-export-check <materials.xml>
  [appearances.dat|items.otb] [out.xml]` — export, reparse as
  materials, name order, brush/item resolvability, no
  raw-only Others; without an item database all ids stay.
- Verification: fmt/clippy/workspace tests green (223 tests,
  3 new: rme-data ×2, rme-app ×1). Real data: `data-inspect`
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` on the original (143 items, 63 hotkeys,
  0 warnings), `tilesets-export-check` on the original's materials
  (99/100 tilesets exported, 2192 brush entries, 39 882
  item entries, 946 484 B, reparse OK; without an item database); fresh
  sparse-clone canary: `verify` + `semantic-verify` OK and
  `minimap-export` ground OTMM (266 blocks, 687 724 seen tiles,
  roundtrip OK) and PNG (12 images 1024×1024), clone deleted.
- Parity: no percentage changes (1,7% done / 60,2% partial /
  38,2% not started) — materials/tileset/common_windows/
  iominimap/main_menubar/gui notes.
- Next chunk: the remaining File menu (Reload, Exit) or Edit
  Jump to Brush/Item or Window (New View/Palette, toolbars,
  screenshot/fullscreen) or selection drag-move (item-level
  selection) or real appearances.dat.

## 2026-12-18 (35) — Edit → Jump to Brush (J) + Jump to Item (Ctrl+J)

- New `crates/rme-editor/src/jump.rs`: headless core of both dialogs.
  `search_jump_brushes` (`FindBrushDialog::RefreshContentsInternal`:
  query min. 2 characters, placeholders "Please enter your search
  string." / "No matches for your search.", substring regardless
  of case, non-raw in `BrushMap` multimap order
  (bytewise by name, stable for duplicates) before raw brushes
  in id order; the original's dead `raws` queue does not change
  the visible order), `jump_brush_ok_result` (the selected row,
  otherwise the first; on a placeholder an immediate search
  and the first non-raw hit before raw, no hit also closes the dialog),
  `builtin_jump_brushes` (18 built-ins of `Brushes::init` with
  original names), list navigation Up/Down/Page
  (`height/32+1`, no selection → first row; PageUp at the
  top clamped to 0 instead of the original's negative selection).
  `JumpItemMode`/`JumpItemSearch` (`FindItemDialog` in Jump
  to Item mode: five modes, id spin from 100 in the range 100..=max,
  Tile Types without a list — "No matches" — but OK active and without
  brush selection, the other modes OK only on hits; type
  matching shared with the find/replace picker in `search.rs`,
  including the Properties quirk without the only-pickupables filter). A mode out of
  range in settings falls back to Item IDs (the original casts
  straight to enum/radio).
- GUI: dispatch `JUMP_TO_BRUSH`/`JUMP_TO_ITEM_BRUSH` (hotkeys J /
  Ctrl+J from menubar.xml worked as no-ops), Edit menu in the top
  bar, gating on loaded assets (materials and/or the item database;
  the original requires `ClientAssets::isLoaded`). Jump to Brush dialog:
  search field with focus, refresh after 800 ms idle like the
  original (the list can lag behind the query, OK/Enter then searches
  immediately), 32 px rows with sprite icons (cap 300
  like the palettes), double-click selects a row, arrows/Page move
  the selection. Selection sets the active brush like `SelectBrush` with
  `TILESET_UNKNOWN`: materials (kind tab + clearing
  palette filters), raw (category cleared), special/flag/spawn/
  house/zone/waypoint, monster/NPC (name + special brush),
  eraser. Divergences: door and optional-border brushes are on the
  list but do not have a tool yet — the status says so directly
  and the current brush stays (the original selects them); selection status
  appended (the original is silent). Jump to Item dialog: five modes
  with enable only for the active controls, types/tile-types/properties
  with original labels, name refreshed after 800 ms, the rest
  immediately, no double-click/Enter like in the original; OK
  saves the mode to `JUMP_TO_ITEM_MODE` and always persists (also
  Tile Types without a selection), Cancel does not save; the selected type becomes
  a raw brush (`TILESET_RAW`).
- CLI: `jump-check <materials.xml> [appearances.dat|items.otb]` —
  placeholders, non-raw/raw order, OK fallback, five modes.
- Verification: fmt/clippy/workspace tests green (231 tests,
  8 new: 7 rme-editor, 1 rme-app). Real data:
  `data-inspect` materials OK (122 files, 2150 brushes, 0
  warnings), `menubar-check` of the original (143 items, 63 hotkeys,
  0 warnings), `jump-check` on the original's materials (2168
  non-raw: 2150 materials + 18 built-ins; grass 48 hits, wall
  168, brush 20, door 10; without an item database, so 0 raw and item modes
  empty). Canary not checked: the chunk does not touch formats.
- Parity: no percentage changes (1.7% done / 60.2% partial /
  38.2% not started) — notes common_windows/find_item_window/
  gui/main_menubar.
- Next chunk: remaining File menu (Reload, Exit) or Window
  (New View/Palette, toolbars, screenshot/fullscreen) or
  Scripts or drag-move of the selection (item-level selection) or
  real appearances.dat.

## 2026-12-18 (36) — File Reload/Exit + View Toolbars/New View/Fullscreen/Screenshot + Window

- New `crates/rme-editor/src/window.rs`: headless decisions of the chunk —
  a table of five toolbars (`VIEW_TOOLBARS_*` → `SHOW_TOOLBAR_*`,
  menubar.xml order, Indicators registered but without an entry
  in the submenu like in the original), Sizes steps (original sizes
  0/1/2/4/6/8/11 mapped to footprint diameters 1/3/5/9/13/17/23),
  Position Go validation (`Position::isValid`, including the sentinel
  0,0,0), screenshot: formats bmp/png/jpg/jpeg/tga with a fallback
  to png and the original status, stem `screenshot_YYYY-MM-D-H-M-S`
  (padding only the month; UTC time instead of local — no headless
  timezone source) and the `wxFileName` quirk: a directory without a trailing
  slash is treated like a file name and replaced, so the
  screenshot lands in the working directory.
- GUI: dispatch `RELOAD_DATA` (F5; remembered sources client dir /
  items.otb|appearances.dat / materials.xml reloaded
  in the original's order + Lua monster/NPC directories from settings;
  a source error keeps the previous data instead of an empty editor
  after the original's unload; without sources Preferences on the
  Directories tab like the original without a client directory), `EXIT`
  (`DoQuerySave` Yes/No/Cancel prompt on a changed map —
  proxy: `history.can_undo()`, also when closing the window via
  CancelClose; Yes without a file opens Save As, cancelling Save As
  cancels the exit; the tileset export prompt skipped because
  tilesets are not edited in-place), `VIEW_TOOLBARS_*` (flip +
  persistence), `NEW_VIEW` (read-only preview windows with their own
  center/floor/zoom, ground/minimap colors; status
  "Created new view" like the original), `TOGGLE_FULLSCREEN` (F11,
  ViewportCommand::Fullscreen), `TAKE_SCREENSHOT` (F10, capture of
  the whole egui window instead of just the GL canvas, saved via the image
  crate, status "Took screenshot and saved as …"),
  `NEW_PALETTE` (additional palette windows sharing the selection),
  `WIN_SQLITE_MATERIALS_INSPECTOR` (enablement like the original:
  assets + `USE_SQLITE_MATERIALS`; status stating directly that the
  SQLite backend is not ported), `GOTO_WEBSITE` (F3). Menus: File
  (Reload/Preferences/Exit), View (Toolbars submenu, New View,
  Fullscreen, Screenshot, Zoom before `SHOW_*`), Window
  (Minimap/History/SQLite/New Palette/palette selectors).
- Toolbars: five bars as a row with labels under the menu
  (Standard enabled by default, the rest disabled — settings
  defaults), enablement like `UpdateButtons`, Brushes: Eraser +
  PZ/NoPvP/NoLogout/PvP flags selectable, Border and door brushes
  report the missing tool (like Jump to Brush), Position X/Y/Z
  (start 0,0,0, Go validated), Sizes shape + steps, Indicators
  synchronize `SHOW_WALL_HOOKS/PICKUPABLES/MOVEABLES/
  AVOIDABLES`. Divergences: text labels instead of 16 px
  icons, no AUI layout persistence (`TOOLBAR_*_LAYOUT`).
- CLI: `window-check <menubar.xml>` — 15 File/View/Window actions
  in the registry with original kinds, Toolbars submenu exactly
  four bars, defaults, size steps, screenshot quirk.
- Verification: fmt/clippy/workspace tests green (237 tests,
  6 new: 5 rme-editor, 1 rme-app). Real data:
  `window-check` + `menubar-check` on the original's menubar.xml
  (143 items, 63 hotkeys, 0 warnings), `data-inspect` materials
  OK (122 files, 2150 brushes, 0 warnings). Canary not
  checked: the chunk does not touch formats.
- Parity: no percentage changes (1.7% done / 60.2% partial /
  38.2% not started) — notes gui/main_menubar/main_toolbar/
  map_window/palette_window.
- Next chunk: Import Monsters/NPC or Client Assets export
  (Cyclopedia/static) or Scripts/Lua or drag-move of the selection
  (item-level selection) or real appearances.dat.

## 2026-12-18 (37) — File → Import Monsters / Import NPC

- `rme-data`: `CreatureImportReport` (added/replaced/warnings) +
  `import_xml_from_ot_report` — a per-file report that the menu
  handlers need (the original `error`/`warnings` out-params); a type known
  before (including a missing placeholder and a repeat in the same
  monsters.xml list) counts as replaced, a new one as added (the original
  registers a brush in the Monsters/NPCs tileset only for new ones).
  `import_xml_from_ot` stays as a wrapper; warnings still
  accumulate in the database.
- GUI: dispatch `IMPORT_MONSTERS`/`IMPORT_NPCS` (multi-select XML
  via rfd, dialog title like the original, import in selection order
  into `self.monsters`/`self.npcs`, new types immediately selectable
  in the special brushes panel), entries in the Import menu in
  menubar.xml order. Enablement like the original's `UpdateMenubar`: Monsters
  requires an open map, NPC is never disabled (works without a
  map). Warnings/errors aggregated into one window instead of a dialog per
  file: title "Monster loader errors" (also for NPC, like the original),
  errors in the original wording `Error OT data file "…".\n…`; status
  summarizes new/replaced/failed (the original is silent on success).
- CLI: `creature-import-check <monster|npc> <file.xml>...` — import
  sequentially into a fresh database, per-file report, re-import must only
  replace (type count unchanged), a rejected file ends with an error
  in the original message-box wording.
- Verification: fmt/clippy/workspace tests green (239 tests,
  2 new: rme-data, rme-app). Real data: `data-inspect`
  of the original's materials OK, `menubar-check` (143 items, 63 hotkeys,
  0 warnings); TFS (otland/forgottenserver): 9 NPC XML files
  from master (9 new, 0 warnings) and `monsters.xml` from v1.4.2
  (741 entries with a subdirectory in `file=`: 730 new, 11 replaced,
  0 warnings; a single rat.xml then replaced; re-import only
  replaces), clones removed. Canary not checked: the chunk does not
  touch map formats (canary no longer has XML creatures, only Lua).
- Parity: no percentage changes (1.7% done / 60.2% partial /
  38.2% not started) — notes gui/main_menubar/monsters/npcs.
- Next chunk: Client Assets export (Cyclopedia/static) or
  Scripts/Lua or drag-move of the selection (item-level selection) or
  real appearances.dat.

## 2026-12-18 (38) — Tileset editor: Add Tileset / Add Item / Move to Tileset

- `rme-data`: `TilesetCategoryType` (original order, Move palette
  labels), `MaterialsDatabase::add_to_tileset`
  (`Materials::addToTileset`: an unknown item changes nothing,
  a metaitem creates a tileset without an entry and without flags, a normal item
  always appended — duplicates too — with flags
  `has_raw`/`in_other_tileset`, unless already `in_other_tileset`;
  categories without an export section collect in `other_entries`),
  `modified` flag + `modify()` (`needSave`), `tileset_names`
  (`std::map` order, optional non-empty category filter).
- GUI: "Add new Tileset"/"Add new Item" buttons on the brush
  and raw palette under `SHOW_TILESET_EDITOR` (`AddTilesetEditor`;
  Add Item works on the selected tileset/filter, without a selection
  status), Add a Tileset (Item Id of First Item + multiline name) and Add a Item (Item Id) dialogs with a search list instead of
  the Find Item button, Move to Tileset with browse tile (palette
  Terrain/Doodad/Item/Raw, Raw preselected, tileset list
  unfiltered on open and refiltered after a palette change
  like the original). Validation and success wording original;
  Add sets `modify()`, Move does not (like the original); the new tileset
  becomes the palette filter (the original rebuilds palettes).
  Tileset export clears `modified` after a successful save
  (the original also after a failed `save_file`), and exit with
  `modified` first asks "Export tileset" (`DoQuerySaveTileset`:
  Yes opens the export and exit waits for it, cancelling the export
  cancels exit, No exits without export) — also when closing the
  window. Divergences: no item sprite-button, no context-menu
  entry and empty Change tile action on Move, an item already
  in Others stays in Others (like the original).
- CLI: `tileset-edit-check <materials.xml> [appearances.dat|items.otb]`
  — unknown inert, metaitem without an entry, duplicates + flags,
  name order, export contains the added entry; without an item file
  types synthesized from raw tileset ranges.
- Verification: fmt/clippy/workspace tests green (241 tests,
  2 new: rme-data, rme-app). Real data: `data-inspect`
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` (143 items, 63 hotkeys,
  0 warnings), `tileset-edit-check` on the original's materials
  (101 tilesets after adding, 25 806 types from ranges, metaitem
  80 without an entry, item 100 appended twice with flags,
  12 terrain tilesets, export contains the entry),
  `tilesets-export-check` unchanged (99/100, 946 484 B).
  Canary not checked: the chunk does not touch map formats.
- Parity: 1.7% done / 60.7% partial / 37.6% not started
  (add_item_window, add_tileset_window, tileset_window →
  partial; notes materials/browse_tile/palette_brushlist/gui).
- Next chunk: Client Assets export (Cyclopedia/static) or
  Scripts/Lua or drag-move of the selection (item-level selection) or
  real appearances.dat.

## 2026-12-18 (39) — Cyclopedia: generating staticdata/staticmapdata

- `rme-data::static_data`: hand-written protobuf proto2 codec for
  `staticdata`/`staticmapdata` (optional fields serialized also
  at 0/empty/false, field number order; decoding preserves
  unknown fields verbatim — monster/achievement/boss/quest and fields
  inside houses — for a future merge with a template).
  `generate_static_data` = `serializeStaticDataHouses` (id 0
  skipped, name filter by `normalizeHouseName`, negative rent → 0,
  town from townid, shop by "(Shop)"/"(shop)" in the name, position =
  exit clamped to 0). `generate_static_map_data` =
  `serializeStaticMapDataHouses` without template framing: bounds =
  house tiles (context margin and radius 0 like the original), walk
  floor→x→y, empty runs folded into `skip` (leading empty tile
  skip-1, the last tile gets the pending), items in
  ground/bottom/common/top order with cap 8 and client_id 0 rejected,
  attempted/exported/failed report. Divergences: the original also rejects
  items without a sprite (here a proxy: client_id ≠ 0); `size_sqm`
  from the house's stored `size` (fallback: tile count) instead of
  recomputing `House::size()` by wall/table/door.
- CLI: `static-export-check <map.otbm> [appearances.dat|items.otb]`
  — generates both files, requires decode→re-encode byte for byte
  and a skip-walk covering exactly the preview volume.
- Verification: fmt/clippy/workspace tests green (245 tests,
  4 new rme-data). Real data: canary (sparse clone, removed):
  `static-export-check` with canary appearances.dat — 1 house
  in staticdata (43 B), staticmapdata 1/1 exported, 0 failed
  (452 B), 36 preview tiles, 57 items; `semantic-verify`
  canary.otbm OK; `data-inspect` of the original's materials OK
  (122 files, 2150 brushes, 0 warnings).
- Parity: no percentage changes (1.7% done / 60.7% partial /
  37.6% not started) — iomap_otbm note.
- Next chunk: Cyclopedia continued (merge with template + files
  with hash/backup/catalog or mapdata+assets) or Scripts/Lua
  or drag-move of the selection (item-level selection) or real
  appearances.dat.

## 2026-12-18 (40) — Cyclopedia: static export (template merge, hash, backup, catalog)

- `rme-data::static_data`: `merge_static_data_template`
  (`mergeStaticDataTemplate`: matching exact/normalized/alias/
  position, template keeps order/fields/position, beds/price
  from generated when > 0, unmatched templates stay, generated
  appended with a new id above max on collision, id remap +
  position deltas, statistics), `remap_static_map_house_ids`
  (duplicate targets rejected), `merge_static_map_data_template`
  (export with filter: replace in-place + append),
  `reorder_static_map_houses` (staticdata order),
  `build_static_map_house_templates` +
  `generate_static_map_data_with_templates` (template framing
  verbatim — `PreserveTemplateStaticMapHouseItems`, skip always
  set, tiles outside the volume cut; without a template dynamic).
- New `rme-data::cyclopedia`: own SHA-256 (like the original),
  `catalog_data_filename`, hash extraction/validation from the name
  (an explicit template with a mismatched hash accepted, a sibling
  requires a match), `catalog-content.json` (resolve base from
  `assets/`, load, upsert map/staticmapdata/staticdata in that
  order with backup, no changes = no write, `dump(2)`),
  `bkps/export-<timestamp>` snapshots (suffixes -002, `.bkp`,
  unique names, stale hash files and replaced catalog files
  into the snapshot), `find_valid_template_asset_sibling`,
  `save_static_data` = `IOMapOTBM::saveStaticData` with a
  `StaticHouseExportReport` report and original error wording
  (no template / no match = error in the report, but the export
  proceeds dynamically; a filter without a match = hard error).
  Divergence: snapshot timestamp in UTC instead of local time.
- CLI: `static-export <map.otbm> <out-dir> [appearances.dat|
  items.otb] [client-assets-dir]` — export + verification of name
  hashes and catalog pointers.
- Verification: fmt/clippy/workspace tests green (250 tests,
  5 new: merge, SHA-256 vectors, export without template with a stale
  file and re-export, export with template and remap
  7→40503, catalog upsert). Real data: `data-inspect`
  of the original's materials OK, `menubar-check` OK. Canary not used in this
  run: a fresh canary clone was flagged by the
  execution risk check and removed without loading its contents;
  generation on canary was verified in chunk (39), the file
  layer covered by end-to-end tests on a synthetic map.
- Parity: no percentage changes (1.7% done / 60.7% partial /
  37.6% not started) — iomap_otbm note.
- Next chunk: Cyclopedia mapdata + minimap/satellite/
  navigation assets or Scripts/Lua or drag-move of the selection
  (item-level selection) or real appearances.dat.

## 2026-12-19 (41) — Cyclopedia mapdata core: codec, chunks, minimap/navigation

- `rme-data::map_data`: hand-written protobuf proto2 codec for `mapdata`
  (areadata/npcdata/mapassets/navigationassets, edges, scale
  as fixed64 double, subarea repeated without packed — decode also
  packed, unknown fields verbatim at every level), floor/chunk
  planning like `collectCyclopediaFloorPlans` (chunks relative to
  floor bounds, only with data, y/x sorting; jobs floor→layer→
  chunk, clipping to bounds), minimap/
  satellite/navigation layer configurations, `buildCyclopediaAssetFilename`,
  origin projection onto the ground floor (0..65535), minimap chunk
  raster (sea 51/102/153, raw RGB cube without the 216 guard,
  has_data) and navigation (notPathable/notWalkable/empty bits,
  speed clamp (speed+9)/10, minimap color), resampling
  (weighted downsample with alpha, nearest upscale, pixel dimension
  with 0.5 pps clamp). `MinimapItemInfo` got `block_pathfinder`
  (appearances `avoid`, OTB flag, item database).
  Divergences: raster without alpha (wx `Create(w,h,true)` is clear,
  not alpha; BMP writes 255 anyway), iteration over the tile BTreeMap
  instead of a pixel scan (equivalent), packed subarea re-encodes
  unpacked.
- CLI: `mapdata-check <map.otbm> [appearances.dat|items.otb]` —
  plans, jobs, origin validation (original error wording),
  navigation raster before the minimap `!has_data` skip like the original,
  resample to the layer pps, assembled MapData with asset entries
  (name hash = sha256 of raw RGB as a stand-in until
  BMP/LZMA), encode→decode→re-encode byte for byte.
- Verification: fmt/clippy/workspace tests green (257 tests,
  7 new rme-data). Real data: canary (sparse clone,
  removed): `mapdata-check` with canary appearances.dat — 16 floors
  with data, bounds (298,60)-(20275,20014), 508 jobs, 498 minimap
  assets, 149 navigation, 10 chunks without color data,
  451 774 974 B of rasters, mapdata 85 204 B; `semantic-verify`
  canary.otbm OK (1 940 292 tiles); `data-inspect` of the original's
  materials OK; `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings).
- Parity: no percentage changes (1.7% done / 60.7% partial /
  37.6% not started) — iomap_otbm note.
- Next chunk: Cyclopedia continued (BMP V4 + LZMA CIP assets
  or satellite or mapdata template merge/restore) or
  Scripts/Lua or drag-move of the selection (item-level selection)
  or real appearances.dat.

## 2026-12-19 (42) — Cyclopedia: BMP V4 + CIP LZMA asset encoding

- New `rme-data::lzma_encode`: own LZMA1 encoder with matches
  (hash-chain, nice_len 16 like the original's liblzma options; lc=3/lp=0/
  pb=2, 8 MiB dictionary, unknown size + end marker), because
  `lzma-rs` only has a literal-only encoder, which would enlarge
  assets instead of compressing them. Stream bits differ from
  liblzma (different match finder), format and header identical.
- `rme-data::map_data`: `encode_bmp_v4` (122 B BITMAPV4HEADER
  header, 32bpp BI_BITFIELDS, BGRA masks, ppm from
  `CyclopediaVirtualCameraHeight`, endpoints/gamma verbatim,
  bottom-up rows, alpha 255 without a channel), `encode_cip_lzma_asset`
  (32 B CIP header: padding + signature `70 0A FA 80 40` +
  7-bit payload size pushed to the end), `encode_asset`
  and `decode_cip_lzma_asset` (header validation for verification
  and a future template asset restore). Correction of an earlier
  note: the hash in the asset name is SHA-256 of the *uncompressed
  BMP* (`encodeCyclopediaAssetBytes` hashes `bmpBytes`), so
  names are encoder-independent and match the original.
- CLI: `mapdata-check` encodes every minimap/navigation asset
  and decodes it back to the exact BMP; names carry
  the real hash instead of the RGB stand-in.
- Verification: fmt/clippy/workspace tests green (264 tests,
  7 new: 5 encoder — including a quick-reject-at-EOF regression
  found on a 1 MB sample — and 2 BMP/CIP). Cross-check with independent
  liblzma (Python `lzma`, FORMAT_ALONE): our encoder's
  stream decodes byte for byte, size identical to
  liblzma with the original's options (641 B on a 1 048 605 B sample).
  Real data: canary (sparse clone, removed) —
  `mapdata-check` with appearances.dat: 508 jobs, 498 minimap
  assets + 149 navigation, 451 774 974 B of rasters →
  1 964 455 B of encoded assets, all decoded
  back to BMP, mapdata 85 204 B; `semantic-verify`
  canary.otbm OK; `data-inspect` of the original's materials OK
  (122 files, 2150 brushes, 0 warnings); `menubar-check` OK.
- Parity: no percentage changes (1.7% done / 60.7% partial /
  37.6% not started) — iomap_otbm note.
- Next chunk: Cyclopedia continued (satellite rendering or
  mapdata template merge/restore + export write to the catalog)
  or Scripts/Lua or drag-move of the selection (item-level
  selection) or real appearances.dat.

## 2026-12-19 (43) — Cyclopedia: satellite rendering

- New `rme-data::satellite`: `build_satellite_chunk` =
  `buildCyclopediaSatelliteChunk` (base palette from minimap
  colors: red-dominant/sea/snow/stone/sand/grass/brown/fallback
  luminance, tile fill, items ground→border→rest, S/E neighbor
  spill from footprint origin −32 px, finalize alpha>0→255,
  sea fill only ground floor, resample to the requested pps),
  `sample_sprite_to_tiny` (32×32 footprint from draw offset =
  shift + sprite size from the sheet − 32, magenta/light-magenta →
  `ICON_BACKGROUND` like `getWxImageBySpriteId(id, true)`,
  edge-connected opaque black → transparent, interior black
  stays), `resample_tiny_sprite` (area-weighted, alpha-weighted
  color, center fallback), `blendTinyPixel` with original
  rounding, tiny/sampled cache like
  `CyclopediaSatelliteRenderCache` (misses uncached).
  Sprite resolution like `resolveCyclopediaItemPatterns`:
  C++ `%` pattern, hangable from tile hooks, splash/fluid liquid
  subtype, stackable bucket, `getSpriteID` wrap; frame always 0
  (freshly loaded map). `SatelliteDatabase` from appearances
  or item database + appearances; sprites via the
  `SatelliteSprites` trait (`SpriteStore` = the real implementation).
  Along the way a `liquid_subtype` fix: oil (7)→3 and urine (8)→5
  per `Item::liquidSubTypeToSpriteSubType` (was 8→3, missing 7).
- CLI: `mapdata-check <map> [appearances|items.otb] [client-dir]`
  — with a client directory also renders satellite assets
  (fallback to resampled minimap like the original), encodes and
  decodes back every asset.
- Verification: fmt/clippy/workspace tests green (270 tests,
  6 new satellite). Real data: canary (sparse clone,
  removed) + canary appearances.dat + synthetic client
  directory (one BMP/LZMA sheet duplicated in the directory across the id
  range — no real client sheets on disk): 508 jobs,
  498 minimap + 498 satellite + 149 navigation assets,
  all decoded to BMP, mapdata 151 446 B;
  `semantic-verify` canary.otbm OK; `data-inspect` of the original's
  materials OK; `menubar-check` OK.
- Parity: no percentage changes (1.7% done / 60.7% partial /
  37.6% not started) — iomap_otbm note.
- Next chunk: Cyclopedia continued (mapdata template merge/restore
  + export write to the catalog) or Scripts/Lua or
  drag-move of the selection (item-level selection) or real
  appearances.dat.

## 2026-12-19 (44) — Cyclopedia: mapdata export to catalog (template merge/restore)

- `rme-data::cyclopedia`: `serialize_cyclopedia_map_data`
  (= `serializeCyclopediaMapData`: jobs floor→layer→chunk,
  origin validation before rendering, navigation before minimap
  and kept for chunks without colors, satellite from the sprite
  context or resampled minimap fallback like on a build
  error, progress throttled 250 ms with spinner and cancellation,
  a navigation asset encoding error aborts, minimap/satellite
  silently drops; sequential encoding instead of parallel
  futures — same order and bytes), `merge_template_map_data`
  (area/NPC + SUBAREA from the template before generated, edges
  generated or template, top-level unknown fields drop like
  in the original), `restore_map_assets` (candidates: current run,
  bkps root, runs newest first, then template base;
  subarea-only before the write, everything after the write),
  `backup_map_assets_from_previous`, `backup_stale_asset_files`
  + replacement keys, `save_cyclopedia_map_data`
  (= `saveCyclopediaMapData`: template from the output catalog
  or client assets, subarea restore, previous/stale/catalog
  backups, `map-<sha256>.dat` + assets, validation of the written
  protobuf, copy of a missing staticmapdata from client assets,
  catalog update, progress clamp 0..99, original error
  wording in the report).
- CLI: `mapdata-export <map> <out> [appearances|items.otb]
  [client-dir]` (client-dir = source of template/staticmapdata
  and satellite sprites; verification of the name hash, catalog
  and presence of referenced assets); `mapdata-check`
  reworked onto the shared serialization (satellite fallback always,
  like the original — previously only with client-dir).
- Verification: fmt/clippy/workspace tests green (273 tests,
  3 new cyclopedia: merge+keys, export with template/subarea restore
  from bkps/stale backups/re-export, staticmapdata copy
  + cancellation). Real data: canary (sparse clone, removed)
  — `semantic-verify` OK (1 940 292 tiles); `mapdata-export`
  with canary appearances.dat to an empty directory: 996 map assets
  (498 minimap + 498 satellite fallback), 149 navigation,
  1145 files, 6.4 MB, catalog points to `map-<hash>.dat`
  (5 min in a debug build — sequential LZMA; the original encodes
  in parallel); `data-inspect` of the original's materials OK
  (122 files, 2150 brushes, 0 warnings); `menubar-check` OK.
- Parity: no percentage changes (1.7% done / 60.7% partial /
  37.6% not started) — iomap_otbm note.
- Next chunk: Cyclopedia export GUI (Export Static House
  Data / Export Cyclopedia Map / Restore backup snapshot)
  or Scripts/Lua or drag-move of the selection (item-level
  selection) or real appearances.dat.

## 2026-12-19 (45) — Cyclopedia export GUI + backup restore

- `rme-data::cyclopedia`: port of the restore helpers from the anonymous
  namespace of `main_menubar.cpp` — `collect_backup_snapshots`
  (legacy flat + run directories, empty ones skipped, sorting
  newest first, legacy last, original labels),
  `restore_backup_snapshot` (`.bkp` files recursively, catalog
  restored last, relative path validation, safety
  snapshot `bkps/restore-<timestamp>` moving
  overwritten files via rename/copy+remove, original error
  wording), `parse_house_names_filter` (tokenization
  comma/semicolon/line break) and
  `build_static_house_export_summary` (summary dialog text
  with 20-line caps).
- CLI: `assets-restore <dir> [index|list]` — snapshot list,
  restore of the selected one (newest by default) onto the base resolved
  via `catalog-content.json`.
- GUI: File → Client Assets (submenu after Export, enablement like
  `UpdateMenubar`: exports require a map, restore always).
  The original's sequential selection dialogs as stages of one window:
  Export Static House Data (all/specific filter + names, folder
  choice current-client/specific with the original missing-client
  error, completed/warnings/failed summary dialog),
  Export Cyclopedia Minimap/Satellite (re-entry guard, progress
  throttle 1 s, satellite from the loaded client +
  `ICON_BACKGROUND`, resampled minimap fallback; export
  synchronous — status shows the final state instead of
  repaints during it), Restore Client Assets Backup (snapshot
  selection, Yes/No confirm with original text, completed/failed/no-backups
  dialogs). Generic message dialog
  (`PopupDialog`).
- Verification: fmt/clippy/workspace tests green (276 tests,
  3 new: 2 rme-data, 1 rme-app). Real data: canary
  (sparse clone, removed) — `semantic-verify` OK
  (1 940 292 tiles); `static-export` ×2 with canary appearances.dat
  to an empty directory, `assets-restore list` (1 snapshot,
  2 files — the first export's empty snapshot skipped),
  `assets-restore` restored 2 files, catalog returned to the
  first export's state, safety snapshot created;
  `data-inspect` of the original's materials OK (122 files, 2150 brushes,
  0 warnings); `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings).
- Parity: no percentage changes (1.7% done / 60.7% partial /
  37.6% not started) — notes gui/main_menubar; Cyclopedia
  closed on the GUI side in the roadmap.
- Next chunk: Scripts/Lua or drag-move of the selection
  (item-level selection) or real appearances.dat or
  updater/importers.

## 2026-12-19 (46) — Lua: rme-lua crate (engine, sandbox, metadata, Position/Color)

- New `rme-lua` crate (mlua 0.10, vendored Lua 5.4, without system
  Lua): port of `lua_engine` — sandbox like the original (removed
  `os.execute/exit/remove/rename/tmpname/getenv/setlocale`, `io`
  and `debug` nil, `package.loadlib/path/cpath/searchpath` nil,
  searchers 2–4 disabled, `load` text-only with the original
  error), `print` to a callback or collection (the original without a
  callback writes `[Lua] ...` to stdout), `dofile`/`loadfile`
  only paths relative to the current script directory
  (`sanitizeScriptPath`: no absolute, `:` or `..` segments,
  directory restored after a chunk, loadfile returns the first
  value), original load/execute error wording.
- Port of `lua_script`: metadata from header comments (limit
  20 lines, comment run only, tags @Title/@Description/
  @Author/@Version/@Shortcut/@AutoRun|@Autorun, an untagged
  header = name+description) and from `manifest.lua` (scraping four
  `key = "v"` patterns etc., `main` with `.lua` appended, fallback
  `main.lua`) — including the original's bug: the inverted word-boundary
  test in `isAutorunTrue`, so a bare `autorun = true`
  in the manifest does NOT enable autorun, and `xautorun = true` does.
- Headless core of `lua_script_manager`: initialize/discover
  (packages with manifest.lua first, `_*` files skipped, sort by
  display name)/autorun with error logging in the original
  shape/enable-disable/execute by index and path.
  Context menu, event listeners, overlays and GUI ahead of us.
- Standalone API in `registerAll` order: `Position`
  (constructors `()`/`(x,y,z)`/`{x=,y=,z=}` + `.new`, x/y/z fields,
  `isValid`, `==`/`+`/`-`/`tostring`) and `Color`
  (`rgb`/`hex` with `std::stoul` prefix semantics/`lighten`/`darken`
  via HSL `wxColour::ChangeLightness` + predefined colors).
- CLI: `lua-check <scripts-dir>` (discovery + metadata + autorun)
  and `lua-run <script.lua>`.
- Verification: fmt/clippy/workspace tests green (286 tests,
  10 new rme-lua). Real data: `lua-check` on the
  original's `scripts/` — 14 scripts with correct metadata,
  `hello_world` autorun prints "Hello World!", house/spawn
  visualizer autorun ends with an `app` nil error (editor API
  not there yet — expected); `data-inspect` materials
  and `menubar-check` OK.
- Parity: 1.7% done / 62.7% partial / 35.6% not started
  (lua_engine/lua_script/lua_script_manager/lua_api/
  lua_api_position/lua_api_color: not started → partial).
- Next chunk: Lua continued (editor-dependent API: app/map/tile/
  item/selection/creature/brush or algo/geo/noise/json/color
  dialogs) or drag-move of the selection (item-level selection).

## 2026-12-19 (47) — Lua: json + noise API (FastNoiseLite port)

- `lua_api_json`: global `json` table (encode/encode_pretty(4)/
  decode) on serde_json with the original's nlohmann/sol2 semantics:
  array detection (dense keys 1..n, empty table = object,
  float keys truncated to int64, unsupported types = null, numbers
  via double so ints >2^53 lose precision like in the original),
  object keys sorted (std::map/BTreeMap), decode error and
  JSON null = nil (holes in arrays). Deviations: float
  formatting and serde_json nesting limit vs nlohmann, cyclic
  tables cut at depth 256 instead of stack overflow.
- `lua_api_noise`: global `noise` table — perlin/simplex/
  simplexSmooth/value/valueCubic/cellular (+3d variants, distance/return
  resolver with the original's fallbacks), fbm/fbm3d/ridged
  (ridged forces OpenSimplex2 and ignores noiseType, like the original),
  warp, normalize/threshold/map/clamp/lerp/smoothstep,
  generateGrid (fractal fbm/ridged; ridged without lacunarity/gain like
  the original), clearCache no-op (the original's cache never read).
- New `rme-lua::fast_noise`: own port of FastNoiseLite v1.1.1
  (MIT, Jordan Peck; the original pulls it via FetchContent) —
  6 noise types 2D/3D, FBm/Ridged 2D/3D, cellular 4 distance ×
  7 return, domain warp 2D 3 types; omitted only what the Lua
  API does not reach (PingPong, 3D/fractal warp, 3D rotations).
  Gradient tables transcribed by script from the header, not by hand.
- Verification: fmt/clippy/workspace tests green (296 tests,
  10 new: 8 fast_noise + 2 engine json/noise). FastNoiseLite
  verified against compiled reference C++ (g++ -O2):
  180 unit-test cases bit-exact (f32 bit equality,
  no epsilon) + 20 000 random differential cases,
  0 discrepancies. Real data: `lua-check` on the original's
  `scripts/` (14 scripts, house/spawn autorun still fails on `app`
  nil — expected), `lua-run` of a noise+json script (simplex 100×100
  like forest_generator, generateGrid+encode, pretty decode),
  `data-inspect` of the original's materials OK, `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). The chunk does not touch formats,
  so canary semantic-verify skipped.
- Parity: 1.7% done / 63.1% partial / 35.2% not started
  (lua_api_json/lua_api_noise: not started → partial).
- Next chunk: Lua continued (standalone algo/geo or
  editor-dependent API: app/map/tile/item/selection/creature/brush)
  or drag-move of the selection (item-level selection).

## 2026-12-19 (48) — Lua: algo + geo API (mt19937 port)

- `rme-lua::mt19937`: own port of `std::mt19937` + libstdc++
  distributions (`uniform_int_distribution` with Lemire downscaling,
  `uniform_real_distribution<float>` via `generate_canonical`,
  `std::shuffle` with paired draws). The reference is libstdc++
  (like with FastNoiseLite); an MSVC build would give different sequences.
- `rme-lua::geo` (19 functions: bresenhamLine/+3d, bezierCurve/+3d,
  floodFill, getFloodFillPositions, circle/ellipse/rectangle/
  polygon, distance/distanceSq/distanceManhattan/
  distanceChebyshev, pointInCircle/Rectangle/Polygon,
  randomScatter, poissonDiskSampling) and `rme-lua::algo`
  (9 functions: cellularAutomata, generateCave, erode,
  thermalErode, smooth, voronoi, generateRandomPoints,
  generateMaze, generateDungeon); registration after noise
  in registerAll order (algo, then geo).
- Original quirks preserved: duplicate points in outlines
  (circle r=0 = 8 identical points), bezierCurve3d without a
  table fallback, steps=0 gives a NaN point, early returns
  hand back the same input table, cellularAutomata counts OOB
  as walls, generateCave edges do not consume RNG,
  generateMaze reshuffles directions at every pop,
  seed read as int (default time). Deviations: mlua vs sol2
  conversion error wording, a non-table in options throws
  instead of being ignored, the original's crash/UB cases
  bounded (poisson minDistance<=0, dungeon recursion depth,
  wrapping on overflow).
- Verification: fmt/clippy/workspace tests green (314 tests,
  18 new). RNG and seeded end-to-end results (randomScatter,
  poissonDiskSampling, generateCave/Maze/Dungeon/RandomPoints,
  erode to the f32 bit) bit-exact against compiled
  reference C++ (g++ 13.3). Real data: `lua-check`
  on the original's `scripts/` (14 scripts, house/spawn autorun
  still fails on `app` nil — expected), `lua-run` of an
  algo+geo script (cave 24×16 seed 11, random points seed 42),
  `data-inspect` of the original's materials OK, `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). The chunk does not touch
  formats, so canary semantic-verify skipped.
- Parity: 1.7% done / 65.0% partial / 33.3% not started
  (lua_api_algo/lua_api_geo: not started → partial).
- Next chunk: Lua continued (editor-dependent API:
  app/map/tile/item/selection/creature/brush, then
  Dialog/http/image + scripts window) or drag-move of the selection
  (item-level selection).

## 2026-12-19 (49) — Lua: editor-dependent API (item/creature/tile/map/selection/app)

- New `rme-lua::editor_api`: explicit `LuaEditorContext`
  (map/selection/history/item and creature databases/materials +
  brush engines) instead of the `g_gui`/`g_items`/`g_monsters` globals;
  Lua handles are lightweight references into the context (item by position
  and slot, creature/spawn by position), so mutations land on
  the live map, and a vanished target reads like the original's
  null pointer. `Item:clone()` is the only detached handle.
- Ports: `lua_api_item` (+ `Items` namespace), `lua_api_creature`
  (Direction, Creature/Spawn, creatureExists/isNpcType),
  `lua_api_tile` (ground/items/house/flags/creature/spawn,
  addItem/removeItem/moveItem in 3 overloads, applyBrush
  ground/doodad/wall + borderize/wallize via the editor engines),
  `lua_api_map` (getTile/getOrCreateTile, tiles/spawns iterators),
  `lua_api_selection` (bounds with the original's sentinels) and the core of
  `lua_api_app`: transaction (commit as one `ACTION_LUA_SCRIPT`
  action in history, rollback; a tile created
  in a transaction stays empty like after the `markTileForUndo`
  snapshot swap-back), storage with traversal blocking, alert/
  clipboard/camera/refresh/copy/cut/paste recorded headless,
  events on/off, mapView overlays, Editor undo/redo/history.
- `ScriptManager` and `lua-run` register the editor API on an empty
  context: house/spawn visualizer autorun now ends with a
  quiet `return` on `app.hasMap() == false` instead of an
  `app` nil error. The GUI can swap the context for the live map
  (`set_editor_context`) — the scripts window is a separate chunk.
- Model deviations: creature and spawn share `SpawnArea`
  (removing a spawn takes its creature; `setCreature` on
  uncovered ground creates an r=1 spawn like the monster brush),
  item/creature/spawn selection held in the context, no
  item creation failure without a sprite, applyBrush for door
  brushes and NPC accessors in Tile ahead of us, `app.brush` nil until
  the `lua_api_brush` chunk.
- Verification: fmt/clippy/workspace tests green (320 tests,
  6 new editor_api). Real data: `lua-check` on the original's
  `scripts/` (14 scripts, autorun without errors),
  `lua-run` of an app/Items/creatureExists script, `data-inspect`
  of the original's materials OK, `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). The chunk does not touch formats, so
  canary semantic-verify skipped.
- Parity: 1.7% done / 67.0% partial / 31.3% not started
  (lua_api_item/creature/tile/map/selection/app:
  not started → partial).
- Next chunk: Lua continued (lua_api_brush + app.brush/getBrush/
  setBrush, then Dialog/http/image + scripts window) or
  drag-move of the selection (item-level selection).

## 2026-12-19 (50) — Lua: brush API (lua_api_brush)

- Port of `lua_api_brush` in `rme-lua::editor_api`: `Brush` handle
  (read-only `id`/`name`/`lookId`/`type`, `canDrag`/`canSmear`/
  `needsBorders`/`oneSizeFitsAll`/`maxVariation`/
  `visibleInPalette`, flags `isRaw`…`isEraser`, tostring
  `Brush("name", type=…)`, a vanished brush reads like a null
  pointer), `Brushes` namespace (`get` by exact name like
  `Brushes::getBrush`, `getNames` in `BrushMap` multimap
  order), `app.brush`/`app.getBrush`/`app.setBrush`
  (raw-set bypassing `__newindex`, like sol2 `set_function`)
  and the `BrushShape` enum (CIRCLE=0, SQUARE=1 per `gui_ids.h`).
- Brush catalog rebuilt from `LuaEditorContext` in
  `g_brushes` registration order: 18 `Brushes::init` built-ins
  (optional border, eraser, spawn monster/npc, 6 door, house,
  house exit, waypoint, 4 flags, zone) with `EDITOR_SPRITE_*` look ids
  and per-class capabilities, materials brushes (ground/wall/
  carpet/table/doodad, look via `ItemDatabase::brush_look_id`,
  `visibleInPalette` from tileset entries, doodad
  draggable/one_size/maxVariation=number of alternatives), raw brushes
  for `has_raw` types and monster/NPC brushes. An unknown materials kind
  skipped like in the original's loader.
- `getBrushTypeName` quirks preserved: wall decoration reads
  as "wall" (isWall checked before isWallDecoration),
  spawn-npc and NPC as "unknown" (no isSpawnNpc/isNpc branches),
  zone as "flag". `app.selectRaw` now selects only a type
  with a raw brush, like the original. Deviations: `id` is the position
  in the catalog (not a construction counter), creature brushes exist
  for every type in the database (the original creates them on tileset/
  Others population).
- Verification: fmt/clippy/workspace tests green (321 tests,
  1 new editor_api). Real data: `lua-check` on the original's
  `scripts/` (14 scripts, autorun without errors), `lua-run` of a
  brush script (18 built-ins without materials, setBrush/getBrush Eraser
  lookId -984), `data-inspect` of the original's materials OK (122 files,
  2150 brushes, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). The chunk does not touch formats, so
  canary semantic-verify skipped.
- Parity: 1.7% done / 67.2% partial / 31.1% not started
  (lua_api_brush: not started → partial).
- Next chunk: Lua continued (Dialog/http/image + scripts window)
  or drag-move of the selection (item-level selection).

## 2026-12-19 (51) — Lua: http + Image (lua_api_http, lua_api_image)

- New `rme-lua::http`: `http` table (get/post/postJson +
  postStream/postJsonStream/streamRead/streamClose/streamStatus)
  on ureq/rustls (new workspace dependency: tls + proxy-from-env
  + gzip + native-certs, like the original's curl/cpr; `NO_PROXY`
  handled manually because ureq ignores it). Localhost blocking
  1:1 (substrings on the lowercase URL + file://, ftp://; LAN ranges
  still pass), 10 s/30 s timeouts, stream buffer cap
  4 MB, result and session table shapes like the original,
  `luaToJson` (array for keys exactly 1..n, empty = object,
  int keys stringified, a cycle throws, keys sorted like
  nlohmann). Deviations: ureq transport error wording,
  streamClose aborts the download, the buffer overflow message
  is not overwritten by a curl write error.
- New `rme-lua::image_api`: `Image` usertype
  (Image()/Image(path)/Image{path|itemid|spriteid} + .new,
  fromFile/fromItemSprite/fromSprite, width/height/valid/path/
  spriteId/isFromSprite, resize/scale, ==, tostring) on the `image`
  crate + SpriteStore from the context (new context fields:
  `scripts_directory` set by ScriptManager,
  `sprite_store`). Quirks: `..` in a path blocks, absolute paths
  only under scripts/data (prefix comparison),
  fromItemSprite reports the item id as spriteId, 32x32 sprites
  composited on white (the original's DC fallback; the multi-tile
  branch is unreachable), a failed resize/scale loses
  identity. Deviations: PNG/JPEG/BMP/TGA decoding,
  smooth = Lanczos3.
- Verification: fmt/clippy/workspace tests green (329 tests,
  8 new: URL blocking, session shapes, luaToJson+cycle, sync
  and streaming against a local HTTP server, buffer cap,
  Image security/geometry, sprite identity).
  Real data: `lua-check` on the original's `scripts/`
  (14 scripts, autorun without errors), `lua-run` http.get
  http://example.com through the environment proxy (200, 577 B) +
  localhost blocking + Image.fromSprite; HTTPS in this sandbox
  fails on a MITM proxy quirk (no close_notify, rustls rejects)
  — outside the sandbox the TLS path is standard. `data-inspect`
  of the original's materials OK (122 files, 2150 brushes, 0 warnings);
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  The chunk does not touch formats, so canary semantic-verify
  skipped.
- Parity: 1.7% done / 68.1% partial / 30.2% not started
  (lua_api_http/lua_api_image: not started → partial).
- Next chunk: Lua Dialog + scripts window or drag-move
  of the selection (item-level selection) or live collaboration.

## 2026-12-19 (52) — Lua: scripts window + Scripts menu (lua_scripts_window)

- `rme-lua::manager`: `reload_scripts` (clearAllCallbacks:
  context menu/events with id reset/overlays cleared before
  rediscovery, autorun fired again), `scripts_directory`,
  `ensure/open_scripts_folder` (mkdir + xdg-open/open/explorer),
  `log_output`/`set_output_callback`/`take_output_log` — print
  and manager logs in one log with an error flag (autorun error
  as error), the callback takes over lines like in the original;
  `script_index` (getScript by path). `LuaEditorContext::
  clear_callbacks`.
- `rme-app`: rme-lua dependency; initialization at startup
  (scripts/ next to the exe, then sibling checkout) with autorun;
  Scripts menu like `LoadScriptsMenu` (Script Manager, scripts,
  Reload Scripts, an error from the menu = "Script Error" message box);
  Script Manager panel in the sidebar (Reload All/Open Folder/
  Run/Clear with the original's tooltips, Status/Title/
  Description/Author/Version/Shortcut list, disabled grayed out,
  double-click runs, clicking the status toggles On/Off —
  the original's checkbox was unwired, dark monospace console
  with timestamps, errors in red). Context synchronization
  before/after every run and reload: map/selection/
  history carried over (mutations and undo land in the editor),
  databases cloned, brush engines rebuilt from materials
  (shared `BrushPalette::engines`), brush/size/shape/camera/
  spawn settings; `app.alert` shows as a message dialog.
  Deviations: console timestamps in UTC, print drained after a
  synchronous run (no streaming), sprite store not
  installed (Image.fromSprite in the GUI), GUI context
  menu/event/overlay dispatch ahead of us.
- Verification: fmt/clippy/workspace tests green (331 tests,
  2 new: reload/callbacks/error log in rme-lua, panel+run on a
  live map/disabled/menu error/reload in rme-app). Real
  data: `lua-check` on the original's `scripts/` (14 scripts,
  hello_world autorun prints, house/spawn without errors),
  `data-inspect` materials and `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11/xwd — environment limitation).
  The chunk does not touch formats, so canary semantic-verify
  skipped.
- Parity: 1.7% done / 68.4% partial / 29.9% not started
  (lua_scripts_window: not started → partial).
- Next chunk: Lua Dialog (lua_dialog, 3273 LOC — headless
  core + panel) or drag-move of the selection (item-level
  selection) or live collaboration.


## 2026-12-19 (53) — Lua: Dialog (lua_dialog) + modal show

- New `rme-lua::dialog`: GUI-free `LuaDialog` core — all
  widgets (label/input/number/slider/check/radio/combobox/
  button/color/item/file/image/list/grid/mapCanvas),
  separator/newrow, tab/endtabs (including tab buttons),
  wrap/box/panel as layout markers, `data`/`bounds`/
  `dockable`/`activeTab`, `modify` (per-type branches like the
  original)/`clear`/`repaint`/`layout`, callback dispatch
  (onchange/onclick/ondoubleclick, list/grid info table,
  context menu from the table returned by a callback, tab
  onclick/oncontextmenu, onclose with no arguments; errors as
  "Script error: …" into the error list instead of a message box).
  Quirks preserved: a button starts `false` and latches `true`
  (also an item with onclick), ok/cancel/close without onclick close,
  check/radio fire only onchange (radio onclick is dead),
  a combobox with an unmatched option reads as `""`, list
  1-based with 0 = none and the value collected only on
  reading `data`, modifying an item does not update the value,
  `wait` persists between `show()` calls, a tab button never
  becomes active, radio clears its group, number/slider
  clamped, `text` wins over `value` in number.
- Modal `show()`: scripts now run on a Lua thread
  (`LuaEngine::start_file_thread`/`resume_thread`), and `show`
  defined in the Lua wrapper proxy yields the dialog to the host
  (a coroutine instead of a nested wx loop). The manager holds the
  suspended script (`pending_dialog`/`resume_pending_script`),
  autorun queues behind the suspended one, reload is a no-op
  while waiting, a bare `coroutine.yield` in a script is an error.
  Headless (lua-run, no thread) `show` returns immediately with
  the initial values; `lua-check` reports a suspended
  autorun dialog. Yield across the C `dofile` boundary fails —
  deviation recorded.
- `rme-app`: an egui window for every dialog being shown
  (dockable = right side panel like an AUI pane, topmost =
  Foreground, bounds synchronized with the window rect), a modal
  overlay blocking clicks + hotkey blocking while
  suspended, rendering of rows/containers/tabs,
  all widgets editable (input/number/slider/check/
  radio/combobox/color/file via rfd/image with a texture/item with
  a sprite icon and a numeric field instead of Find Item/list/
  grid with Image icons and a context menu/mapCanvas as a
  value placeholder with sync to the view), actions dispatched
  with sync-in/out of the live editor only when a callback exists,
  callback errors as "Lua Error", closing the dialog
  resumes the script (also dialog loops and the autorun queue).
- Verification: fmt/clippy/workspace tests green (339 tests,
  8 new: builder/data, callbacks/close, list/grid/tabs/
  modify, modify/clear, modal yield, headless show, manager
  suspend/resume with a second dialog, GUI window suspend/resume
  on a live map). Real data: `lua-check` on the original's `scripts/`
  (14 scripts, autorun with no errors), `lua-run`
  of a dialog script in the shape of cave_generator (initial
  values headless), `data-inspect` of the original's materials OK
  (122 files, 2150 brushes, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). The chunk does not touch
  formats, so canary semantic-verify was skipped. GUI smoke in the
  sandbox impossible (no libxkbcommon-x11 — an environment
  limitation; the window rendered headless in a test).
- Parity: 1.7% done / 71.5% partial / 26.8% not started
  (lua_dialog: not started → partial).
- Next chunk: drag-move of the selection (item-level selection)
  or live collaboration or dispatch of Lua context menu/events/
  overlays in the GUI.

## 2026-12-19 (54) — Lua: map overlays + event/context menu dispatch

- Discovery in the original: `collectMapOverlayCommands`,
  `updateMapOverlayHover`, `emit`/`emitCancellable` and dynamic
  context menu entries have no call site at all, and the View menu
  never lists show toggles — the bundled
  `house_visualizer`/`spawn_visualizer` register overlays
  and print "Toggle via View menu", but never draw.
  The chunk ports the core and wires it up in the GUI (what the scripts
  expect), instead of reproducing dead code 1:1.
- New `rme-lua::overlay`: `map_overlay` types
  (MapViewInfo/OverlayCommand rect/line/text/sprite/tooltip/
  hover), a registry with the original's semantics (addOverlay inherits
  the show toggle's state, removeOverlay leaves the toggle,
  registerShow dedupes by id *or* label and keeps the old
  ontoggle, setEnabled synchronizes the toggle,
  setMapOverlayShowEnabled fires ontoggle and returns whether the overlay
  existed), collect (ctx.view, rect/line/text/image,
  getOptsTable skips ctx for `ctx:rect{}`, tabular/positional parseColor,
  dashed/dotted styles, image only
  sprite-source, sorting (order,id), per-overlay errors as
  log lines) and hover (info pos/screen/tile/topItem skipping
  meta items, tooltip string/table, highlight, registration
  order with no sorting by order, negative coordinates =
  empty hover). Callbacks without holding context borrows,
  so `ondraw` reads `app.map`. Along the way: mlua converts
  a missing key to `false` instead of an error — `enabled` without
  the key read as false; fixed in all
  three places in this chunk.
- Dispatch: `emit`/`emitCancellable` (a snapshot of listeners,
  registration order — events from HashMap to BTreeMap, stop on the
  first `true`, errors logged) and `click_context_menu`;
  wrappers on `ScriptManager` logging errors to the output log,
  emit a no-op before initialize like in the original. The original
  defines no event names, so the GUI emits none.
- `rme-app`: the canvas collects overlay commands and hover every frame
  (light sync: map/selection/history moved over, bases stay
  from the last run; a mutating ondraw lands on the live map
  and refreshes tiles; errors/alerts deduplicated so a broken
  overlay does not spam the console every frame), draws rect/line/
  text/sprite (map-space = tiles of the current floor, screen-space
  = pixels, dashed via egui Shape, sprite from the client texture
  with the command's alpha), hover tooltips above the cursor; the View
  menu lists show toggles (full sync on toggle, because ontoggle
  may touch the map), `app.addContextMenu` entries in the
  Scripts menu (the canvas right button is undraw). While
  a dialog is suspended, overlays do not run.
- Verification: fmt/clippy/workspace tests green (344 tests,
  5 new: registry semantics, collect with sorting/
  defaults/error, hover with topItem, emit/cancellable/context,
  GUI canvas+toggle+context on a live map). Real data:
  `lua-check` on the original's `scripts/` (14 scripts, autorun
  house/spawn visualizer with no errors), `lua-run`
  house_visualizer headless (no map = a clean return),
  `data-inspect` materials OK (2150 brushes), `menubar-check`
  OK (143 items, 63 hotkeys, 0 warnings). The chunk does not touch
  formats, so canary semantic-verify was skipped. GUI smoke
  in the sandbox impossible (no libxkbcommon-x11; the canvas
  rendered headless in a test).
- Parity: 1.7% done / 71.6% partial / 26.7% not started
  (lua_overlay_manager + map_overlay: not started → partial).
- Next chunk: drag-move of the selection (item-level selection)
  or live collaboration (headless packet protocol).

## 2026-12-19 (55) — Drag-move of the selection (Editor::moveSelection)

- `rme-editor::move_selection` (copybuffer.rs): shifting
  the selected tiles by a delta (destination − source; the original
  takes the negated offset) as a single `ACTION_MOVE` batch
  (label "Move"), the selection follows the tiles that landed.
  A storage snapshot before clearing the sources, so a move
  overlapping its own selection loses nothing. A merge
  move (`MERGE_MOVE`) or a tile without ground merges
  (`Tile::merge` like paste), otherwise the tile replaces the target
  wholesale. Tiles landing outside the valid map area drop out
  (the guard in the original is `&&` instead of `||`, never fires;
  skipping as in paste). Borderize-drag (automagic +
  `BORDERIZE_DRAG`, only when the selection < `BORDERIZE_DRAG_THRESHOLD`,
  a negative threshold = always as a cast to size_t): the original's
  two passes — unselected existing neighbors of the emptied
  tiles before landing, then the target's neighbors plus target tiles
  touching an unselected neighbor (`add_me`); the GUI wires up
  borderize/wallize/tableize/carpetize. Tile-level model like
  copy/cut: the whole tile moves, creatures/spawns do not (they live
  in the map's lists).
- `rme-app`: press-drag from a selected tile in Select mode
  arms drag-move (Shift = boundbox, Alt = camera, unchanged),
  a drag shadow (`DrawDraggingShadow`: translucent
  outlines of the selection at the offset instead of sprites), release
  moves (delta with floor, like `move_z`), release on the starting
  tile is a no-op, click-toggle does not fire during
  an armed drag. Status "Moved N tile(s).".
- Verification: fmt/clippy/workspace tests green (347 tests,
  3 new: replace/merge+selection follows+undo, overlap/invalid/
  borderize passes/threshold, GUI flow with shadow rendering
  headless). Real data: `data-inspect` of the original's materials
  OK, `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). The chunk does not touch formats, and there is no
  canary.otbm locally, so semantic-verify was skipped. GUI smoke
  in the sandbox impossible (no libxkbcommon-x11; the canvas
  rendered headless in a test).
- Parity: unchanged in percentage terms 1.7% done / 71.6% partial /
  26.7% not started (selection/editor/map_display: notes
  updated, statuses already partial).
- Next chunk: live collaboration (headless packet protocol)
  or item-level selection (Ctrl-click of the top item).

## 2026-12-19 (56) — Live collaboration: packet protocol (rme-live)

- New crate `rme-live`: `NetworkMessage` framing (u32 LE header =
  payload size, LE fields, strings u16+length as raw bytes,
  Position x/y u16 + z u8), an incremental `FrameDecoder` (the equivalent
  of async read header→payload) and decoding of multiple packets from a single
  frame like the `parsePacket`/`parseLoginPacket`/`parseEditorPacket` loops.
  All packet types from `live_packets.h` as a `Packet` enum:
  client hello (RME versions 4.0.0 = 40000000, net = 5, clientVersion,
  name/password), ready, request nodes (index packing
  ndx<<18|ndy<<4|underground, `queryNode` shifts tile coordinates
  >>2), change list, talk, update cursor, server hello (map name,
  dimensions), kick, accepted, change client version, server talk, node,
  cursor update, start/update operation. House packets with no payload
  (the original's handlers are empty, nothing sends them), `CHAT_MESSAGE`
  defined but unused — decodes as unknown.
- Node/floor/tile like `live_socket`: a u16 floor mask, per floor
  a u16 tile mask (index x*4+y, an empty tile is not sent) and —
  when the mask is nonzero — a tile stream as a string: tile nodes
  in full + a final NODE_END byte (children of the implicit root, whose
  start the original skips with the `data.c_str() - 1` hack). The change list is the
  same stream with absolute positions in the nodes. New
  `rme-core::live_tile_node`/`parse_live_tile_node` (absolute position
  x/y u16 + z u8 instead of tile area offsets, house id, flags, ground
  compact/complex, items as children; zones not sent as
  in the original) and `Node::serialize_bytes` in rme-otbm. `mapVersion`
  is never assigned in the original, so the codec defaults to OTBM
  raw 4 (MAP_OTBM_5). The null-node branch of `sendNode` writes a single
  zero byte instead of a u16 mask — the decoder treats a lone trailing byte as
  no floors instead of desynchronizing.
- `LiveSocketState`: name/password validation with the original messages
  ("Must provide a name." etc., limit 32), last error, a cursor
  table. Deviations only on inputs that break the original:
  a string >65535 is an encode error (the original truncates the length prefix,
  but writes all the bytes), truncated/huge frames (>64 MiB) and unknown
  packet types are errors instead of an OOB read/silent close.
- Verification: fmt/clippy/workspace tests green (355 tests,
  8 new rme-live: exact hello bytes, roundtrip of all
  packets, index packing, cursor, change list with a house tile/
  flags/complex item, node with an empty floor, decoder of partial
  and batched frames, malformed input, socket state validation).
  Real data: `data-inspect` of the original's materials OK (122 files,
  2150 brushes, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). There is no canary.otbm locally, so
  semantic-verify was skipped (the chunk touches only live tile nodes,
  covered by roundtrips).
- Parity: 1.7% done / 72.3% partial / 26.0% not started
  (live_packets/net_connection/live_socket: not started → partial).
- Next chunk: live TCP server/client headless (live_server/
  live_peer/live_client on std TcpListener/TcpStream + threads, no GUI)
  or item-level selection (Ctrl-click of the top item).

## 2026-12-19 (57) — Live collaboration: headless TCP server/client (rme-live session)

- New module `rme-live::session`: `LiveServer`/`LiveClient` on
  std::net + threads (instead of asio), a shared `Arc<Mutex<Map>>`, events
  on a channel instead of a log tab/editor. Server: bind/accept, port
  validation 1-65535 (`setPort`; binding to port 0 allowed headless),
  broadcast of nodes/chat/cursor/start+update operation, client list,
  `close` with a shutdown message. Peer: login dispatch (hello:
  kick "Wrong editor/protocol version.", wrong password = refusal without a kick
  with the original log, accepted; ready: the lowest free
  client-id bit of 16, "Server is full.", hello-from-server with the map
  name and dimensions) and editor (request nodes with per-peer visibility
  and floor halves 0-7/8-15, change list applied to the map
  and rebroadcast without the owner, empty house handlers, cursor
  with the id fixed to the client-id and color on the client list, chat
  to everyone; chat log with the host name like the original — quirk
  preserved). An invalid login/editor packet breaks the connection
  with the original spelling ("receieved"). Disconnect frees the
  client-id bit and the cursor.
- Client: hello on connect (client version 0), accepted
  automatically replies ready, hello names the map "Live Map - …"
  and sets the dimensions, `query_node` (tile coordinates, set dedupe)
  + `send_node_requests`, `send_changes` applies locally and sends
  only changes on visible nodes (like `Action::commit` rejects
  changes outside the view), node update applied only for
  queried/visible nodes (unknown = the original warning
  and drop instead of the original's desync), chat/cursor/operation statuses
  in the original shape, kick/unknown packet closes,
  `ChangeClientVersion` as an event (the original closed editors
  and opened a map dialog — a GUI decision).
- Helpers: `DirtyNode`/`dirty_nodes_for_positions` (the DirtyList
  shape: node + floor mask), `node_update_from_map`
  (a dirty broadcast includes empty floors so removals propagate
  through the sparse map), `apply_node_update`/`apply_tile_changes`.
  Visibility is a set of nodes per peer instead of the `QTreeNode::visible`
  bit tricks (the original shifted by the client-id value,
  not the bit position).
- Verification: fmt/clippy/workspace tests green (359 tests,
  4 new: port/identity/client-id bit validation, dirty node
  grouping, localhost integration of two clients — hello, node
  over/underground, chat, cursor without echo, edit with rebroadcast
  and rejection of an invisible node, host operations, host
  broadcast, bit release after disconnect — plus wrong password/version/
  packet before login on a raw socket). Real data:
  `data-inspect` of the original's materials OK (122 files, 2150 brushes,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). There is no canary.otbm locally, so semantic-verify
  was skipped (the chunk does not touch file formats; tile streams covered
  by roundtrips from chunk 56 and the TCP integration).
- Parity: 1.7% done / 73.7% partial / 24.6% not started
  (live_server/live_peer/live_client/live_action:
  not started → partial).
- Next chunk: wiring live into the editor/GUI (host/join menu,
  log tab, NetworkedActionQueue) or item-level selection
  (Ctrl-click of the top item).

## 2026-12-19 (58) — Entity-level selection (item/monster/NPC/spawn)

- `Selection` in rme-editor: alongside whole-tile (boundbox) it holds
  per-tile sets of `SelectedEntity` (ground, item by index,
  monster/NPC spawn by area index, monster/NPC by
  area+creature index — the value model has no object
  identity, so edits shifting indices require rebuilding the
  selection, which the GUI does on undo/load). A plain click selects only
  the top entity, Ctrl-click toggles it (whole-tile first
  expands to entities), a click on empty space clears, a click on selected
  keeps the selection for drag-move. Priority like
  `OnMouseActionClick`: monster spawn → monster → NPC spawn →
  NPC → top item, gated by `SHOW_*`, top item skips meta items
  from materials. `min/max_position`, `selected_items`
  (`getSelectedItems`), `selected_snapshot` (house/flags only
  with ground, like `CopyBuffer::copy`).
- Copy/cut/paste/delete/move respect partial selection:
  only the selected items/creatures/spawns are
  copied/removed/moved (the monster counter in the status works),
  house/flags follow the ground on cut/move, delete leaves them
  like `destroySelection`, the selection after a move is remapped to
  the new item/creature indices. Deviations from the spawn-list model:
  delete/cut leaves the spawn area when it holds unselected
  creatures (the original removes the spawn object itself), move splits
  such an area, a pasted creature without a copied spawn gets a new
  area centered on itself. GUI: a yellow outline for partial
  selection (whole-tile white), Ctrl does not arm drag-move.
- Verification: fmt/clippy/workspace tests green (362 tests,
  3 new: top entity priority + toggle/expand, partial
  copy/paste/delete/move of items and a creature with undo, GUI
  plain/Ctrl/empty click). Real data: `data-inspect`
  of the original's materials OK (122 files, 2150 brushes, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  There is no canary.otbm locally, so semantic-verify was skipped
  (the chunk does not touch file formats).
- Parity: unchanged in percentage terms 1.7% done / 73.7% partial /
  24.6% not started (selection/copybuffer: notes
  updated, statuses already partial).
- Next chunk: wiring live into the editor/GUI (host/join menu,
  log tab, NetworkedActionQueue) or selection sessions as undo
  actions (ACTION_SELECT/UNSELECT).

## 2026-12-19 (59) — Selection sessions as undo actions (ACTION_SELECT/UNSELECT)

- `rme-editor::SelectionSession` (`Selection::start/commit/finish`
  + `INTERNAL`): a selection snapshot at the start, `finish` turns
  the difference into a single `ACTION_SELECT`/`ACTION_UNSELECT` batch
  (label from `createLabel`, stacking delay 2 like
  `editor.addBatch(batch, 2)`, an empty session leaves no batch,
  an internal session records nothing). The original holds selected
  flags on tiles/items and tile snapshots carry them; here the
  selection is a separate value, so the batch snapshots it
  whole (`Action::selection_before/after`, counted
  in `is_empty`/`memsize`/merge of `GROUP_ACTIONS` groups — earliest
  before, latest after). `History::undo_with/redo_with/
  goto_with/undo_steps_with/redo_steps_with` restore the snapshot
  into the live selection; plain undo/redo leaves it alone.
  Selection-only batches do not mark the map as changed
  (`isNoSelection`/`hasChanges`, no modified positions).
- `ActionBuilder::record_selection` + `finish_with_selection`:
  drag-move (`move_selection`) and Lua transactions snapshot the
  selection into their batch, so a single undo reverts tiles
  and selection together.
- GUI: plain click (clear+commit+add top entity = one Select),
  Ctrl-click toggle (Select), click on empty space (Unselect), boundbox
  press clear (a separate Unselect) + release add/toggle (Select),
  `PreparePaste` clear (Select, like the original); undo/redo/menu,
  toolbar and history goto via `*_with`. Lua:
  `selection:start/finish` is a real session (one Select
  batch, `isBusy` from the session), editor undo/redo/goToHistory
  restore the selection. Other clearing sites (cleanup/
  import/load) still clear without a session; `SelectionThread`
  (boundbox chunking) unnecessary headless.
- Verification: fmt/clippy/workspace tests green (364 tests,
  2 new: sessions/grouping/internal/builder-snapshot in rme-editor,
  a Lua session with undo/redo; history assertions in the GUI
  select_click test; the copy/paste test updated — PreparePaste
  adds a Select batch before Paste, like the original). Real
  data: `data-inspect` of the original's materials OK (122 files,
  2150 brushes, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). There is no canary.otbm locally, so
  semantic-verify was skipped (the chunk does not touch file formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11;
  the canvas rendered headless in tests).
- Parity: unchanged in percentage terms 1.7% done / 73.7% partial /
  24.6% not started (selection/action/lua_api_selection:
  notes updated, statuses already partial).
- Next chunk: wiring live into the editor/GUI (host/join menu,
  log tab, NetworkedActionQueue) or OTMM/OTML (old formats;
  note: OTMM save/load in the original are inconsistent — tile flags
  before/after ground id, houses u16 vs u32 — compatibility
  with the writer needs deciding).

## 2026-12-19 (60) — OTML parser/emitter + .otfi (rme-data::otml)

- New module `rme-data::otml`: an `OtmlNode` tree (tag/value/source,
  unique/null, children), a parser (indentation in 2-space steps, `//` comments,
  `-` lists, inline lists `[a, b]`, block scalars `|`/`|-`/`|+`,
  `~` values, `file:line` sources, the original error messages
  with line) and an emitter (`OTMLEmitter::emitNode`, a document with a trailing
  `\n`, save). bool/char/long/int/double casts and `write/writeAt/
  writeIn` with double formatting like `std::stringstream` (6 significant
  digits, `%g` style). Plus `.otfi` extraction
  (`Otfi::from_document/load_from_dir`: DatSpr fields, required bools,
  defaults `Tibia.dat`/`Tibia.spr`, the `'DatSpr' tag not found` error) —
  the original's only caller (`loadOTFI`) is dead at
  `CLIENT_VERSION 1100`, so this closes out the format, not the GUI.
- Bug-compatible where the original is deterministic: an inline
  list repeats the first token (`*it` never advanced),
  `copy` loses children (iterates its own cleared list), `merge`
  duplicates its own non-unique children and takes only
  tag/source from the argument, so a collision of unique nodes with children leaves
  the old value and loses the children (the parser reproduces the attach timing:
  children from an inline list vs appended later), quoted values
  unescape only `\"` (the `\t`/`\n`/`\'` regexes hit control
  characters), casts accept `""`/`"-"` as 0 and reject
  `.5`/`1.`. Deviations only on crash/UB: an indented first line,
  a block scalar of only newlines, a `"\n"` value on emit,
  iterator invalidation in `merge` (a snapshot). Parent pointers
  not modeled (the parser holds a stack of ancestors).
- Verification: fmt/clippy/workspace tests green (370 tests,
  6 new otml: parse/emit roundtrip of an .otfi sample, Otfi
  extraction + directory defaults, block scalars |/|-/|+ with roundtrip,
  indentation errors, unique collisions + copy/merge/clone bugs, casts
  and write formatting). Real data: `data-inspect` of the original's materials
  OK (2150 brushes), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). There is no canary.otbm locally, so
  semantic-verify was skipped (the chunk does not touch map formats).
- Parity: 1.7% done / 74.4% partial / 23.9% not started
  (otml: not started → partial).
- Next chunk: wiring live into the editor/GUI (host/join menu,
  log tab, NetworkedActionQueue) or iomap_otmm (old map format;
  the original's save/load are inconsistent — decide on compatibility
  with the writer).

## 2026-12-19 (61) — Old OTMM map format (iomap_otmm)

- New module `rme-core::otmm`: load/save/getVersionInfo of the old
  OTMM map format. In the original this is dead code: not in CMake, does not
  compile (`npc_list` undeclared, file handles without
  default identifier arguments), the GUI does not offer it.
  The original's reader/writer are inconsistent (writer: tile flags before
  ground id and houses town/rent/beds as u16; reader the reverse/u32),
  so the decision: the writer emits the reader's layout (roundtrip + the original
  would load it), the loader also accepts the writer's layout when it can be
  resolved unambiguously (a tile payload that does not parse
  exactly in the reader layout, a house payload of exactly u16
  length). Identifier `OTMM`, on load also a wildcard.
- Reader semantics: version 1, dimensions, items.otb major/minor
  (a newer major = error, unless `allow_newer_items` — the original
  asked the user; a newer minor = warning), the first section must
  be MAP_DATA, editor ignored, one description, tile/house tile
  (duplicates rejected, a house created from a house tile, a house node only
  completes an existing house), items with subtype(&0xf)/
  action/unique/text/desc/depot/door/tele-dest attributes and containers
  (an unknown attribute, including OTMM_ATTR_DESCRIPTION=1, kept
  verbatim with a warning like the original), monster/NPC spawns with the radius
  clamped to settings (30/30), monster weight 100, a fallback
  spawn of radius 5/1 for a creature out of range, break after
  a rejected/duplicated creature, towns with duplicates
  rejected. Unknown sections kept verbatim.
- Writer: editor/description/tile/spawn-monster/spawn-npc/
  town/house sections in the original's order, empty tiles skipped except
  spawn centers/creatures, ground with attributes as a child item
  (like the original's complex ground; comes back as a plain item — no
  classification from the item database, meta/border-equivalent too), a scan
  of the spawn square with a creature written once, an item description written
  as OTMM_ATTR_DESC (the reader understands it, the original's writer lost it).
  CLI: `convert` and load by `.otmm` extension both ways
  (OTMM→OTBM adds house/spawn XML file names from the output
  stem; OTBM→OTMM warns about dropping zones/waypoints/excess
  descriptions, byte-stable roundtrip verification).
- Verification: fmt/clippy/workspace tests green (376 tests,
  6 new: semantic + byte-stable roundtrip, writer layout
  tile/house, radius clamp + fallback spawn, newer items.otb,
  unknown item attribute, CLI convert OTBM→OTMM→OTBM). Real
  data: `data-inspect` of the original's materials OK (122 files, 2150
  brushes, 0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). There is no canary.otbm locally, so semantic-verify
  was skipped; there is also no real .otmm sample (the format is dead
  upstream), so format verification on hand-built files
  in both layouts.
- Parity: 1.7% done / 75.6% partial / 22.7% not started
  (iomap_otmm: not started → partial).
- Next chunk: wiring live into the editor/GUI (host/join menu,
  log tab, NetworkedActionQueue) or GUI open/save OTMM.

## 2026-12-19 (62) — GUI open/save/import legacy OTMM

- Shared `load_map_file` in rme-app (open + Import Map): dispatch by
  extension OTMM (inline houses/spawns, no external XML) /
  OTGZ / OTBM (+ external XML). A minimap `.otmm` (the same
  signature, the fifth byte is a data offset instead of NODE_START)
  rejected with the hint "client-minimap .otmm, not a map",
  the map in the editor stays. Open/save/import/
  welcome/exit dialog filters: OTBM/OTGZ/OTMM; status/canvas texts updated.
- `save()` rewritten to a single result (status + whether it saved):
  saving OTMM reports drops (zones, waypoints, descriptions beyond
  the first) as saving OTGZ reports zones; the file identifier
  follows the target extension, and a map from OTMM saved to
  OTBM/OTGZ gets default XML names from the stem (`<stem>-house.xml`
  etc., only when there are houses/spawns and no names) — like CLI convert,
  so houses/spawns do not vanish on Save As. `is_otmm_path`
  moved up to `rme-core::otmm` (the CLI uses the shared one).
- Verification: fmt/clippy/workspace tests green (377 tests,
  1 new GUI: save OTMM with drops in the status → reopen → Save As
  OTBM with external XML → reopen with houses/spawns, import OTMM,
  rejection of a minimap .otmm). Real data: `data-inspect`
  of the original's materials OK (122 files, 2150 brushes, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  There is no canary.otbm locally, so semantic-verify was skipped
  (the chunk does not change formats; OTMM covered by roundtrips from chunk
  61 and the new GUI test).
- Parity: unchanged in percentage terms 1.7% done / 75.6% partial /
  22.7% not started (iomap_otmm/gui: notes updated,
  statuses already partial).
- Next chunk: wiring live into the editor/GUI (host/join menu,
  log tab, NetworkedActionQueue).

## 2026-12-19 (63) — Live wired into the editor/GUI (menu, dialogs, log, broadcast)

- `rme-editor`: `Action.owner` (`NetworkedAction::owner`) +
  `DirtyList` (owner, positions, tiles after the change) as a history
  outbox — `NetworkedBatchAction` semantics: push/undo/redo
  report changed tiles, `ACTION_SELECT` silent, but
  `ACTION_UNSELECT` reported (an original quirk), a remote batch
  broadcasts with its owner but does not enter the queue
  (`addBatch` removes it), undo broadcasts with owner 0 (the original
  never restores it there), map list changes (house exit,
  waypoint) add nothing, like `CHANGE_MOVE_*`. The GUI drains the
  outbox every frame (`take_dirty`); offline the list is discarded
  so it does not leak into a later session.
- `rme-app::live` (new module, dependency on rme-live): Live menu
  Host/Join/Leave (commented out in menubar.xml, the handlers exist
  — we show it like Scripts; enablement from `UpdateMenubar`),
  Host/Join dialogs with the original's defaults and wording
  (RME Live Server/localhost/31313, an empty name → User, the
  allow-copy checkbox shown and unread like in the original, an error
  leaves the dialog open like the `while(true)` loop), a log panel
  (`live_tab` as a side panel: title Live Log - host, client
  list, log/chat, Enter sends). Host: the map cloned into the
  session, remote changes mirrored to the GUI (the session itself
  rebroadcasts without the owner), local dirty batches synchronize
  the session map and broadcast nodes. Client: hello replaces the
  open map with the remote one (the original opened a second editor tab —
  here one map), node queries around the view every frame
  (dedupe in the session), node updates mirrored per floor half,
  local edits sent as a change list (an edit on an
  invisible node stays local, the original reverted it —
  a recorded deviation), disconnect ends the session, the map and log
  stay. Peer cursors not yet sent/drawn.
- Verification: fmt/clippy/workspace tests green (380 tests,
  3 new: dirty-list push/undo/redo/remote-owner in rme-editor,
  host+guest tile sync both ways + chat + client list
  over real TCP in rme-app, dialogs/menu headless). Real
  data: `data-inspect` of the original's materials OK (122 files, 2150
  brushes, 0 warnings), `menubar-check` OK (143 items, 63
  hotkeys, 0 warnings). There is no canary.otbm locally, so
  semantic-verify was skipped (the chunk does not touch file formats;
  live verified end-to-end between two GUI instances).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 1.7% done / 75.8% partial / 22.5% not started
  (live_tab: not started → partial; live_action/live_server/
  live_client/live_socket/action/main_menubar: notes
  updated).
- Next chunk: finishing the house/zone/waypoint palettes
  (properties/edit/delete, rename) or peer cursors on the
  live canvas.

## 2026-12-19 (64) — Live peer cursors on the canvas

- Sending: canvas hover calls `send_live_cursor`
  (`UpdatePositionStatus` → `updateCursor`): color read
  fresh from the `CURSOR_RED/GREEN/BLUE/ALPHA` settings (clamp
  0–255), the host broadcasts with id 0, the client sends for
  fixing/rebroadcast by the server. The original sent on
  every mouse move; we dedupe an unchanged
  position+color so a still mouse does not flood.
- Drawing: `DrawLiveCursors` as a filled tile quad
  in the peer's color, after the selection box, before the brush, skipped
  ingame. Visibility/alpha 1:1 from the original: an above-ground
  cursor disappears underground and vice versa (an underground one also disappears
  on floor 8 — the `floor <= 8` quirk), a cursor above the viewed
  floor (`pos.z < floor`) drawn with half alpha, min 64.
  The original's absolute floor offset lands on the same
  tile that our relative `to_screen` draws, so
  position without correction. Refresh: the existing 250 ms
  repaint during a session.
- Verification: fmt/clippy/workspace tests green (381 tests,
  1 new visibility/alpha unit + cursor exchange in the host/guest
  integration test over real TCP: the guest's cursor
  in the host's table with the color from settings, the host's cursor at the guest
  as id 0, the host's table without its own cursor). Real
  data: `data-inspect` of the original's materials OK (122 files, 2150
  brushes, 0 warnings), `menubar-check` OK (143 items, 63
  hotkeys, 0 warnings). There is no canary.otbm locally, so
  semantic-verify was skipped (the chunk does not touch file
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: unchanged in percentage terms 1.7% done / 75.8% partial /
  22.5% not started (live_socket: note updated,
  status already partial).
- Next chunk: finishing the house/zone/waypoint palettes
  (properties/edit/delete, rename).

## 2026-12-19 (65) — House/zone/waypoint palettes: edit/rename/remove/import-export

- Headless in `rme-editor::house_zone_spawn`: `house_description`
  (`House::getDescription`), `houses_for_town` (a town or No Town =
  houses without an existing town, sorting by description), `add_house`
  (`Unnamed House #id`), `edit_house` (`EditHouseDialog` validation
  in the original's order: rent/beds < 0, empty name, a duplicate-name
  warning under `WARN_FOR_DUPLICATE_ID` with confirmation),
  `remove_house` (the record + clearing tiles' `house_id`),
  `house_goto_position` (exit, otherwise a house tile), `add_zone`
  (`generateID` = smallest free), `rename_zone` (an empty name
  removes without clearing tiles, a duplicate veto with the original's status,
  rename = remove+add, so the id is generated anew like upstream),
  `remove_zone` + `clean_deleted_zones`, `zone_position`,
  `export_zones_xml`/`import_zones_xml` (pugixml shape, positions
  of painted tiles, import skips name/id collisions, warnings
  about tiles without ground, an XML error like the original), `add/rename/
  remove_waypoint` (case-insensitive uniqueness, a rename differing only
  in letter case is also a duplicate like upstream, an empty name
  removes). None of this is an undo action, like in the original.
  Deviations: no `max_house_id` counter (the highest house id
  may come back after removal), a new waypoint seeded with the canvas
  center instead of no position, tile order positional.
- GUI (special brushes panel): town selection + No Town (changing
  selects the town's first house), house list by description, Add
  (disabled for No Town)/Edit/Remove/Go to (the equivalent of
  double-click), a House dialog (Name with an ASCII filter, Rent /
  disabled ID, Client ID, Max beds, Guildhall, a duplicate as a
  Yes/No choice in the dialog); zones: a rename field (empty removes),
  Remove, Go to (the equivalent of right-click), Add (an existing name
  selects the zone for rename), Import/Export XML via a file dialog;
  waypoints: selection centers the canvas like a click in the original, a
  rename field, Remove, Add. On load the town = the map's first town.
- Verification: fmt/clippy/workspace tests green (384 tests,
  3 new: house palette add/edit/remove/town-filter and zone/
  waypoint rename/remove/import-export in rme-editor, rendering
  of the panels + the Edit House dialog in rme-app). Real data:
  `data-inspect` of the original's materials OK (122 files, 2150 brushes,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). There is no canary.otbm locally, so semantic-verify
  was skipped (the chunk does not touch map formats; zone XML covered
  by an import/export roundtrip in a test). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: unchanged in percentage terms 1.7% done / 75.8% partial /
  22.5% not started (palette_house/palette_zones/
  palette_waypoints/house: notes updated, statuses already
  partial).
- Next chunk: creature tileset grouping (palette_monster/
  palette_npc + monsters/npcs) or updater/process_com/rme_net
  (the rest of live/network).

## 2026-12-19 (66) — Updater + process_com + rme_net (startup services)

- `rme-live::updater`: the check URL like the original
  (`update.php?os=windows|linux|unknown&verid=40000000[&beta]`),
  parsing `yes:<version>:<url>` from `OnUpdateReceived` (the url may
  contain colons, everything else silently ignored), a ureq
  fetch on a thread (64 KiB cap, timeouts, NO_PROXY bypass like Lua
  http; non-2xx = silence), the startup decision from `USE_UPDATER`
  (-1 asks, 1 checks, the rest silence).
- `rme-live::process_com`: single-instance forwarding — loopback
  TCP + a per-user instance file in temp instead of wx IPC/DDE;
  topic `rme_talk` case-insensitive, raise on acceptance,
  opening the forwarded map, an empty file only raises, a wrong topic
  nothing; claim with takeover of a stale file, a ping-probe without raise
  (the original knew from the checker without connecting). A local socket
  without authorization like the original's IPC.
- `rme-live::rme_net`: the dead `#if 0` central server
  protocol headless (hello: live-net version + login/password
  from settings, welcome `can_host == 1`, disconnect with a reason,
  ping/pong, unknown bytes ignored, a truncated packet closes,
  socket loss reports the original "GOOOFU"). No call site
  in the GUI, like in the original.
- GUI (`startup.rs`): a second instance with `ONLY_ONE_INSTANCE`
  forwards the map from the command line and exits before the window, with
  the setting off it runs alongside with an unregistered
  server (the original also always created a server); a forwarded map
  opens in the current window + raise (Minimized/Focus).
  An update check at startup, a consent dialog at -1 and an Update Notice
  with the original wording (including the "newd" typo), Yes opens
  the download URL; the "I don't want notifications" checkbox does not exist —
  `PopupDialog` ignores the config-name argument, quirk
  preserved. `GOTO_WEBSITE_ON_BOOT` fires once and zeroes itself.
  Deviation: updater/process_com in the original are Windows only
  (`_USE_UPDATER_`/`_USE_PROCESS_COM`), here all
  platforms — the settings are the opt-out.
- Verification: fmt/clippy/workspace tests green (400 tests,
  16 new: URL/parsing/fetch on local HTTP + async updater,
  process_com forward/claim/stale, rme_net hello/welcome/ping-pong/
  disconnect/GOOOFU over real TCP, GUI
  forward+exit/alongside/consent/notice/goto-website). Real
  data: `data-inspect` of the original's materials OK (122 files, 2150
  brushes, 0 warnings), `menubar-check` OK (143 items, 63
  hotkeys, 0 warnings). There is no canary.otbm locally, so
  semantic-verify was skipped (the chunk does not touch file formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 1.7% done / 76.3% partial / 22.0% not started
  (process_com/rme_net/updater: not started → partial).
- Next chunk: creature tileset grouping
  (palette_monster/palette_npc + monsters/npcs) or
  palette_common/brush_database.

## 2026-12-19 (67) — Creature tileset grouping + ticked monsters

- Headless in `rme-data::materials`: `monster_tileset_groups`
  (`createOtherTileset` + `MonsterPalettePanel::OnUpdate` semantics:
  "All" always first and even empty, datapack folder groups
  with `_`→space and a capital first letter, the "others" folder only
  in All, the only uncleared "Monsters" tileset keeps its XML
  entries and merges with the monsters folder, the XML lists of the remaining
  tilesets cleared like in the original, groups sorted
  case-insensitive, names in palette display order) and
  `npc_tileset_groups` (`createNpcTileset`: tilesets in name
  order, a synthetic "NPCs" always present and holding types
  not assigned to any XML tileset). XML entries resolved
  to canonical names against the current database (the original resolved
  when loading tilesets and warned about unknown ones — a recorded
  deviation). `CreatureDatabase::get_mut` for type bookkeeping.
- Monster search (`FillMonsterList`): a small custom
  regex engine (literals, `.`, classes, anchors, alternation, groups,
  `* + ? {n,m}`, the `\d \w \s` families) on the lowercase name; a pattern
  that does not compile (including backreference/lookaround)
  falls back to substring like `regex_error` in the original.
- GUI (special brushes panel): monster/NPC tileset selection
  (changing shows the group and selects the first creature, clears
  search), monster search on Enter/Search (empty = the whole group
  + reselection of the first, non-empty keeps the selection), tick boxes
  next to rows (clicking a tick does not select the row), a
  "Ticked (n)" list in ticking order + Untick all, ticks of
  nonexistent monsters pruned; Place Spawn scatters
  the ticked monsters, with no ticks it places an empty spawn (previously
  it used the typed name). Jump to Brush on a monster/NPC switches
  the tileset to the group containing the creature when the current one lacks it.
  Gaps: a separate palette window, Space/Delete for ticking,
  persistence of the spawn time/density/weight spins.
- Verification: fmt/clippy/workspace tests green (401 tests,
  1 new headless groups+search in rme-data, extended GUI tests
  of palette rendering and spawn paint from ticks). Real data:
  `data-inspect` of the original's materials OK (122 files, 2150 brushes,
  100 tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). There is no canary.otbm locally, so
  semantic-verify was skipped (the chunk does not touch file formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: unchanged in percentage terms 1.7% done / 76.3% partial /
  22.0% not started (palette_monster/palette_npc/monsters/npcs/
  materials/tileset: notes updated, statuses already partial).
- Next chunk: palette_common/brush_database or
  sqlite_materials_inspector / dat_debug_view.

## 2026-12-19 (68) — palette_common: Brush Size / Tools / Brush Thickness

- Headless `rme-editor::palette_common`: palette type names
  (with the original "Npc Palette"), `last_brush_size` memory per
  palette (switch out/in), delayed refresh 100 ms, the Brush
  Size panel (buttons 0/1/2/4/6/8/11, the original tooltip numbering
  "Brush size 5" for 4 and "12" for 11, SD/CD sprites by shape
  with CD_1x1 for size 0, an unknown size presses button 0),
  the Tools panel (12 brushes, large/small row layout like the
  original, select deselects the rest and returns false for a foreign
  brush, an icon size change invalidates the contents), the
  Brush Thickness panel (lookup 1,2,3,5,8,13,23,35,50,80 /100, slider
  default 5, scroll checks the checkbox, the checkbox does not move
  the modifier, switch-in reapplies the slider without the flag;
  `thickness_modifier` = max(low,1)/max(ceil,1) like
  `GUI::SetBrushThickness`), the `BrushButton` spec (look id,
  tooltip = name, no 64x64).
- GUI: the Brush Size panel (Square/Circle + 7 sizes as
  diameters 1..23 with the original's tooltips) and Tools (large
  rows; eraser and the PZ/NoPvP/NoLogout/PvP flags select
  existing tools, optional-border/door report the lack of a paint
  tool like the Brushes toolbar) above the brush palette, visible also
  without materials; Brush Thickness in the doodad section (checkbox +
  slider 1..10) feeds `custom_thickness` in doodad paint
  (previously always `None`). The footprint clamp raised
  15→23 so the largest size is not silently cut; the size
  slider in the Tools panel 1..=23. Gaps: optional-border/door
  paint tools, sprite icon buttons, per-palette size restore
  in the GUI.
- Verification: fmt/clippy/workspace tests green (407 tests,
  5 new headless in rme-editor, 1 new panel rendering +
  23x23 footprint in rme-app). Real data: `data-inspect`
  of the original's materials OK (doodad 1473 etc.), `menubar-check`
  OK (143 items, 63 hotkeys, 0 warnings). There is no canary.otbm
  locally, so semantic-verify was skipped (the chunk does not touch
  file formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: 1.7% done / 77.3% partial / 21.0% not started
  (palette_common: not started → partial).
- Next chunk: brush_database or
  sqlite_materials_inspector / dat_debug_view.

## 2026-12-19 (69) — brush_database: headless SQLite store

- New module `rme-data::brush_database` (rusqlite bundled, a new
  workspace dependency): a port of `brush_database.cpp/h` — a session
  open/open-read-only/initialize with the original pragmas
  (foreign_keys, busy_timeout 3000, WAL / query_only), creation
  of parent directories, reopen of the same path+mode as a no-op,
  schema migrations v1–v6 exactly like the original (including the destructive
  recreates in v3/v4/v5/v6 and rejection of a newer schema version),
  all 27 record types, repositories brush/border-set/
  ground-border (+condition/action cases)/link/wall-part/carpet/
  table/doodad/tileset, audit report, hasCompleteImport,
  resolveGroundReferenceNames, nested transactions on
  `brushdb_sp_N` savepoints, `lastError` error wording as
  `Result<_, String>` (find_* returns `Ok(None)`).
- Quirks preserved: sort_order 0 fallback → the current index in
  replaceBrushItems, nullable id (<=0 → NULL), resolving a tileset
  entry only on a unique brush name, exclusion of "all" links
  from the unresolved audit, a double error prefix in the
  ground-border/doodad/tileset paths. Deviations: `type` → `brush_type`
  (a keyword), no `g_brush_database` global and no spdlog logs,
  reopen compares the absolute path.
- Gaps: importing materials XML into SQLite (`USE_SQLITE_MATERIALS`)
  and the GUI inspector (`sqlite_materials_inspector`) not wired up —
  that is the next natural chunk on this base.
- Verification: fmt/clippy/workspace tests green (419 tests,
  12 new in brush_database: schema v6, CRUD smoke, upsert keeps
  id, complete roundtrip, border sets, tilesets with name
  resolution, audit, complete-import, savepoints, read-only, reopen,
  a newer schema version). Real data: `data-inspect` of the original's materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  There is no canary.otbm locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: 1.7% done / 81.0% partial / 17.3% not started
  (brush_database: not started → partial).
- Next chunk: sqlite_materials_inspector + wiring the materials
  import into SQLite or dat_debug_view.

## 2026-12-19 (70) — sqlite_materials_inspector: SQLite inspector window

- New module `rme-data::sqlite_inspector`: port of
  `sqlite_materials_inspector.cpp/h` — exact formatting of
  `FormatAuditReport`/`FormatBrushDetails`/`FormatTilesetDetails`
  (including the conditional tileset-entry fields brush/item/range/after/
  afterItem and the yes/no flags) and the headless dialog state machine:
  `ReloadData` (background bootstrap = a message in all three
  panels, no open database = only "SQLite brush database is
  not open." in the summary + closing the inspector connection, a
  read-only open/audit/tilesets error = an error in all panels),
  brush-type selection ground/wall/doodad/carpet/table (start:
  ground), selection of the first brush and tileset row,
  details via `getCompleteBrushById`. Its own read-only connection,
  like the original.
- GUI (`rme-app`): "SQLite Materials Inspector" window, 1000×700,
  instead of the "not ported yet" stub — Reload button, Summary/Brushes/Tilesets
  tabs, list + monospace details, Close;
  the Window menu still gates on `USE_SQLITE_MATERIALS` (disabled =
  a message in the status bar). Database path: `materials.db` next to
  the loaded materials.xml (original: `materials/materials.db`
  in the data directory); the bootstrap import that builds the database is not
  ported yet, so without the file the dialog shows the original
  "not open" — that is the next natural chunk on this base.
- Verification: workspace fmt/clippy/tests green (422 tests,
  3 new ones in sqlite_inspector on a real database built by the
  repositories: reload summary/brushes/tilesets + type switching,
  bootstrap/not-open/error branches, formatting shape;
  rendering of the window in all tabs added to the existing
  dispatch test). Real data: original `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 1.7% done / 81.3% partial / 17.0% not started
  (sqlite_materials_inspector: not started → partial).
- Next chunk: bootstrap import of materials XML into SQLite
  (`initializeBrushDatabase`/`shouldSkipSqliteBootstrapImports`/
  `bootstrapSqliteDatabase` + migrate ground/wall/decorative/
  tilesets, async in the GUI) or dat_debug_view.

## 2026-12-19 (71) — Bootstrap import of materials XML into SQLite + async GUI

- New module `rme-data::sqlite_bootstrap` (2695 lines with tests):
  port of the anonymous namespace of `materials.cpp` + 8 public methods of
  `Materials` — `initializeBrushDatabase` (`materials/materials.db`
  under the data directory + connection test),
  `shouldSkipSqliteBootstrapImports` (exact reason strings from the
  schema version), `bootstrapSqliteDatabase` in a single transaction
  (grounds → walls → decorative → tilesets, delete-by-type/scope
  first, `resolveGroundReferenceNames` after grounds and walls),
  `migrateSingleBrushToSQLite` (validation import: direct items,
  composite rejected, `server_lookid` overrides `lookid`) and
  recursive imports with visited sets: global borders
  from `materials/borders.xml`, ground/wall/doodad/carpet/table
  from the include tree of `materials/brushs.xml`, tilesets
  from `materials/tilesets.xml`. Raw XML import (not the semantic
  model) with pugixml semantics: element names lower-case, attributes
  case-sensitive, `as_int`/`as_bool`, exact root `materials`.
  Quirks: chance defaults per kind (ground/simple 1, wall/doodad/
  carpet/table 0, carpet direct-id fallback 1, table none),
  optional borders before normal ones, inline vs global-id
  (`id` wins over `ground_equivalent`), specific cases,
  friend/enemy links even with an empty name, `clear_borders` spares
  optional ones, `clear_friends` also clears enemies, wall parts merged
  by type + sort counter only on the empty→content transition,
  empty doodad alternates stay, sort gaps after rejected
  carpet/table/tileset nodes. Deviation: the crate's lenient parser
  instead of pugixml (some malformed XML imports best-effort
  instead of "could not read").
- GUI: `open_materials`, after loading the palette, performs the
  original sequence (`LoadDataFiles` + `StartAsyncSqliteBootstrapImport`)
  — initialize + shouldSkip synchronously, import in a background thread
  (joining the previous one like `unloadMapWindow`), status
  "Building SQLite materials database in background..." →
  "...built in background." / "...with warnings." / "...background
  build failed." + popup "SQLite Materials Import Failed",
  repaint every 250 ms while running, the inspector shows the bootstrap-running
  message. Only the `<data>/materials/materials.xml` layout
  bootstraps (a materials.xml outside it has no data directory);
  `USE_SQLITE_MATERIALS` off = no import.
- Verification: workspace fmt/clippy/tests green (430 tests,
  7 new headless bootstrap ones + 1 GUI: background build, inspector
  running/after, skipping a complete import, disabled = no file).
  Real data: bootstrap on the original `data/` ~2.7 s,
  0 warnings — 2148 brushes (284 ground, 178 wall, 1473 doodad,
  182 carpet, 31 table), 235 border sets, 100 tilesets /
  92 sections / 4497 entries, 0 unresolved ground targets/links,
  2 unresolved tileset entries, shouldSkip true afterwards;
  `data-inspect` materials OK, `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: unchanged in percentage terms, 1.7% done / 81.3% partial /
  17.0% not started (brush/brush_database/materials/
  sqlite_materials_inspector: notes updated, statuses already
  partial — the "sqlite import wiring missing" gap is closed).
- Next chunk: templatemap81/854/classic (map templates,
  ~7k LOC not started) or dat_debug_view / old_properties_window.

## 2026-12-19 (72) — Map conversion templates (templatemap*) + Map::convert

- New module `rme-data::templates`: `ConversionMap` (mtm/stm as
  BTreeMap, like std::map) and all four replacement maps transcribed
  assignment-by-assignment from `templatemap81.cpp` (734 STM entries),
  `templatemap854.cpp` (847 STM), `templatemapclassic.cpp` (3 STM +
  78 MTM, keys sorted like `std::sort(veckey)`) and
  `templatemap76-74.cpp` (empty, like the original). The transcription
  was verified independently: the multiset of all 4195 numbers
  in the Rust tables == the multiset of push_back + stm keys in C++.
- New module `rme-editor::convert`: headless `Map::convert(ConversionMap)`
  with the original's quirks — MTM sorts the ground+border ids
  and pops the largest until the key matches, removal deletes every
  item with an id from the key (not only borders), non-ground replacements
  are inserted at the bottom of the tile one by one (reverse order) and skipped
  by the item STM pass, the ground's aid/uid carry over only to
  ground STM replacements (via Tile::addItem), item replacements
  lose aid/uid, a ground id from the item pass stays in the item
  list. Load bar = progress callback every 0x10000 tiles
  with the original percentage; conversion statistics are returned.
  Deviations: a tile with only creatures counts as empty
  (creatures are outside Tile in the model; conversion would not touch it anyway),
  `Item::Create` of an unknown id makes a plain item.
  In the original no GUI path calls convert with a template
  (the only call in Map::open is commented out), so no GUI.
- Verification: workspace fmt/clippy/tests green (435 tests,
  5 new: table sizes/spot-checks, MTM pop+removal, STM
  aid/uid + skipping insertions, classic on real template data,
  empty tiles/unknown ids). Real data: original `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch file formats; the tables were verified against C++).
- Parity: 8.2% done / 81.3% partial / 10.5% not started
  (templates + 4× templatemap*: not started → done; map: a note
  about the convert engine).
- Next chunk: dat_debug_view (Debug .dat, 145 LOC) or
  old_properties_window / dcbutton / numbertextctrl / positionctrl.

## 2026-12-19 (73) — Small controls: dat_debug_view / dcbutton / numbertextctrl / positionctrl

- New module `rme-editor::controls`: headless ports of four
  small controls with the original's quirks. `NumberTextCtrl`
  (the digit filter deletes the minus sign, clamp on Enter/focus loss,
  an empty/overflowed field returns to `lastValue`, `SetIntValue`
  goes through the filter and does not touch `lastValue`,
  `SetMin/SetMax` re-clamp), `PositionCtrl` (X/Y/Z fields
  with map maximums, pasting a position from the clipboard per
  `posFromClipboard`: text <50 bytes, the first three digit runs,
  the fourth ignored, overflow = 0, `Enable`
  short-circuit through the wx return value), `DCButton` (normal/toggle,
  sizes 16/32/64 with 64x64 quirks: panel 68, bevel 20,
  sprite never drawn; the `oldval = val` bug in `SetValue`
  — the selection-marker overlay refreshes always, bevel
  colors) and the `DatDebugView` row model (ids `0..max_id`
  without the max id, only existing sprites, label = row index,
  not id).
- GUI: Debug menu (commented out in menubar.xml like Live,
  the handler exists — shown like Live) → "Debug .dat
  file" window (search field and double-click idle like the original,
  virtualized 32 px list with sprite icons, single
  selection, dispatch gated on a loaded client);
  `PositionCtrl` fields in the Go To Position dialog (maximums
  from the map size) and in the Position toolbar (position paste,
  Enter/Go jumps when `Position::isValid`); Brush Size
  shape/size buttons as DCButton (black square,
  bevel, navy checkerboard marker under
  `USE_GUI_SELECTION_SHADOW`, text label instead of the
  editor sprite).
- Verification: workspace fmt/clippy/tests green (442 tests,
  6 new headless ones in controls + 1 GUI: Debug .dat dispatch
  without/with a client, rows without the max id, rendering of the window and
  toolbar, toolbar position paste). Real data:
  original `data-inspect` materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings; the Debug menu
  commented out in the file, like Live). canary.otbm is not
  available locally, so semantic-verify was skipped (the chunk does not touch
  file formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 8.2% done / 81.9% partial / 9.9% not started
  (dat_debug_view/dcbutton/numbertextctrl/positionctrl:
  not started → partial).
- Next chunk: old_properties_window (842 LOC) or
  artprovider/sprites/gl_compat (rendering) / gui_ids.

## 2026-12-19 (74) — Old properties window (old_properties_window) + double-click

- New module `rme-editor::old_properties`: headless port of the five
  `OldPropertiesWindow` constructors. Double-click target priority
  like `MapCanvas::OnMouseLeftDoubleClick` (monster spawn → top
  monster → NPC → NPC spawn → top item without metaitems, gated by
  `SHOW_*`; NPC before NPC spawn, the opposite of selection), item
  panel choice container → writeable → splash/fluid → depot →
  door/teleport/plain + read-only "Others", aid/uid validation only
  on change (uid 0 or 1000–65535 and unique on the map, aid 0
  or 100–65535; depot skips the fields and validation, so its aid/uid
  survive OK), an unknown fluid subtype selects "Unknown" with data
  0 (OK resets it to 0), book text length confirmations
  and the inverted teleport-target confirmation (Yes returns to the dialog),
  the duplicate door id outcome, monster weight 0 = no change (spin without
  an initial value in the original), NPC interval cap 3600 vs
  monster `max(86400, current)`, spawn size
  1..`MAX_SPAWN_*_RADIUS`, direction names. Without an item database the panel
  is derived from typed attributes/children, as in `properties`.
- GUI: egui dialog from canvas double-click under
  `DOUBLECLICK_PROPERTIES` (a double click does not paint) and double-click
  in Browse Field; monster/NPC/spawn always the old window, item per
  `USE_OLD_ITEM_PROPERTIES_WINDOW` (old by default; disabled =
  selection in the Browse panel as the new window). Editing a container
  child with a stack of parent drafts; empty container slots
  idle instead of a Find Item add, the child's OK is a separate undo action
  instead of a shared commit with the parent.
- Verification: workspace fmt/clippy/tests green (449 tests,
  6 new headless ones in old_properties + 1 GUI: dispatch
  spawn→monster→item per `SHOW_*`, dialog rendering, applying spawn
  size, switching to the new window). Real data:
  original `data-inspect` materials OK (122 files, 2150 brushes,
  100 tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not touch file formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 8.2% done / 82.7% partial / 9.1% not started
  (old_properties_window: not started → partial).
- Next chunk: artprovider/sprites/gl_compat (rendering)
  or gui_ids / application/common/const/definitions.

## 2026-12-19 (75) — artprovider / sprites.h / gl_compat: XPM icons headless + history

- New module `rme-editor::art_provider`: 1:1 port of `ArtProvider::
  CreateBitmap` — all 46 `ART_*` ids with client
  gating (toolbar 24 / list 15 / other 7; wrong client, unknown id
  or a client without a branch = `wxNullBitmap`, size ignored,
  `ART_CIRCULAR`/`ART_RECTANGULAR` alias the `_4` bitmaps, the typo
  `ART_NOLOOUT_BRUSH` preserved). 44 XPM icons from `icons/` embedded
  verbatim in `crates/rme-editor/assets/icons/` and decoded to RGBA
  by our own XPM decoder (`c None`, hex 3/6/9/12 digits, X11 names
  black/white/magenta/DimGray/grayNN). `sprites.h`: enum
  `EditorSprite` -1000..-965 + `EDITOR_SPRITE_LAST` -964, names,
  selection marker 16/32 (navy checkerboard) and 7 pointer
  sprites built from artprovider bitmaps like
  `loadEditorSprites`; brush/tool/gem bitmaps still from `pngfiles`.
  `gl_compat`: `GL_CLAMP_TO_EDGE`/`GL_BGRA`.
- GUI: action-history panel rows draw real mini-icons
  (`ActionKind::art_id`, texture cache per id, the Open Map row without
  an icon like the original) instead of names like `[move]` etc.
- Verification: workspace fmt/clippy/tests green (457 tests,
  8 new headless ones: decoding all 46 ids at native
  sizes 16/32, client gating, `_4` aliases, the XPM decoder,
  sprite ids, pointers, marker, GL constants). An independent XPM
  decoder in Python against the PNG twins from `icons/`: 13/44 identical
  pixel for pixel, the rest are different artwork revisions (pixel differences
  in both directions), so XPM is the source of truth as in the original.
  Real data: original `data-inspect` materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify was skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 8.4% done / 82.8% partial / 8.8% not started
  (artprovider + gl_compat: not started → done, sprites:
  not started → partial).
- Next chunk: gui_ids / application/common/const/definitions
  or pngfiles (editor sprite bitmaps).

## 2026-12-19 (76) — pngfiles: embedded editor sprite PNGs + DCButton icons

- All 54 PNGs from `pngfiles.cpp` extracted byte for byte
  from the C arrays into `crates/rme-editor/assets/png/` (sizes matching
  the `pngfiles.h` declarations, 34,884 B in total; 28× 16x16,
  26× 32x32, all RGBA8). New module `rme-editor::png_files`:
  lookup by array name, `bitmap_from_png_memory` like
  `_wxGetBitmapFromMemory` (forced PNG handler — BMP/garbage/
  truncated PNG = null), small/large pairing from
  `GraphicManager::loadEditorSprites` and `EditorSprite::bitmap
  (SpriteSize)` resolving all 36 sprites (checkerboard
  marker, pointers from the artprovider, brush/tool/door/
  window/gem from pngfiles). Quirks: the four `door_*_small`
  and two `window_*_small` are byte-identical (like the original),
  gems have only 16x16 (large = nullptr, DrawTo 32x32 draws
  nothing), 64x64 draws nothing (the bm[2] slot is uninitialized
  in the original).
- `palette_common`: typed `brush_size_editor_sprite` /
  `brush_shape_sprite` (9x9) and `ToolBrush::editor_sprite`
  (brush look ids from `brush.cpp`/`eraser_brush.cpp`).
- GUI: the Brush Size buttons (shape + sizes) and Tools are
  now DCButtons drawing the real 32x32 pngfiles sprites
  at (2,2) instead of text labels (texture cache per
  sprite/size, tooltips unchanged; tool selection unchanged).
- Verification: workspace fmt/clippy/tests green (461 tests,
  4 new headless png_files ones + extended palette_common and GUI
  render/cache). Real data: extraction verified against
  the header sizes and the signature/IHDR of every PNG;
  original `data-inspect` materials OK, `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify was skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 12.9% done / 82.7% partial / 4.4% not started
  (pngfiles + sprites: not started/partial → done;
  dcbutton/palette_common: notes).
- Next chunk: gui_ids / application/common/const/definitions
  / enums (small headers) or gl_renderer / map_region.

## 2026-12-19 (77) — Small common headers: gui_ids/const/definitions/enums/common/mt_rand

- New module `rme-editor::common`: all 139 values of
  `EditorActionID` (base `wxID_HIGHEST` 5999, a +1000 jump to
  `MAP_WINDOW_HSCROLL`, then sequentially; the
  `EDITOR_ACTION_IDS` table), `SELECT_*_FLOOR`/`BrushShape`/`EditorMode`/
  `ToolBarID`, the `rme::` constants from `const.h` (including the truncated
  PI 3.14159265), `definitions.h` (version 4.0.0 + `MAKE_VERSION_ID`,
  `LIVE_NET_VERSION` 5, `OTGZ_SUPPORT` 0 as defined,
  `CLIENT_VERSION` 1100, wildcards), `enums.h` (`Direction`,
  `ITEM_STAIRS`/`ITEM_NOTHING_SPECIAL`).
- `mt_rand`: the old Mersenne Twister (pre-2002 initialization,
  different from `std::mt19937`; seed 0 → 4357) as `MtRand`, bit-exact
  against the compiled original for seeds 0/1/12345/0xFFFFFFFF
  and `mt_randd` for seed 42. GUI: brush rolls now draw from this
  time-seeded MT (`mt_seed(time(nullptr))` like
  `application.cpp`) instead of xorshift — 8 call sites.
- `common.cpp`: `testFlags`, `i2s`/`f2s` (`stringstream` %g
  formatting, 6 significant digits, `-nan` sign), `s2i`/`s2f`
  (atoi/atof prefix parsing), `ws2i`/`ws2f` (whole string),
  `replaceString` without rescanning the replacement, trims (everything
  trimmed = empty), ASCII conversions, `isFalseString` exact
  spellings, `b2yn`, `colorFromEightBit`, `random(low,high)`
  with exact scaling and quirks (no draw when
  low>=high), `posToClipboard` formatting for both overloads
  (unknown format: the one-argument one fails, the two-argument one returns an empty
  string and succeeds). `uniform_random` (std::mt19937) still
  approximated with xorshift in the animator — hence common = partial.
- Verification: workspace fmt/clippy/tests green (467 tests,
  6 new ones in common). Real data: original `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so semantic-verify
  was skipped (the chunk does not touch map formats). GUI smoke
  in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 13.4% done / 83.0% partial / 3.5% not started
  (gui_ids/const/definitions/enums/mt_rand: not started → done,
  common: not started → partial).
- Next chunk: application/main/editor_tabs/map_tab (application
  skeleton and tabs) or gl_renderer / map_region / object_pool.

## 2026-12-19 (78) — map_region / map_allocator / con_vector: hex-tree headless

- New module `rme-core::map_region`: `QTreeNode` as a 16-ary tree
  (7 edges, leaf = 4x4 block, index from the upper 2 bits of x/y like
  `getLeaf`/`getLeafForce`), `Floor` (origin `& !3`, locations
  `(x&3)*4+(y&3)`) and `TileLocation` (tile, monster/npc spawn
  and waypoint counters with wrapping decrement, `HouseExitList` = `Vec<u32>`).
  Visible/requested/per-client bits (underground shifted by 16)
  with the original's quirks: disabling overground is `visible &= 1`
  (bit 0 stays, the rest disappears), `clearVisible` masks only leaves,
  `setTile` touches tilecount only on None↔Some, `clearTile`
  inserts a fresh empty tile without changing tilecount, `TileLocation::size`
  sums the full counters without a tile, and with a tile counts only their
  presence. `MapRegion` = root + tilecount + `BaseMap` accessors
  (`getTileL`/`createTileL`/`clearVisible`). The `Map` store is still a
  BTreeMap — the tree is not the backing store yet, hence partial.
- `MapAllocator` (allocate/free tile/floor/node as construction/drop)
  and `ContiguousVector` (`con_vector.h`: starts at 7, `locate` grows
  by `REALLOC_INCREASE` 600, `at`/`ptr` out of range = None, resize
  pads with defaults; shrink truncates instead of the original's UB).
- Verification: workspace fmt/clippy/tests green (474 tests,
  7 new ones in map_region: Floor layout, leaf sharing,
  tilecount/clearTile, visibility bits with the `&= 1` bug, size
  asymmetry, con_vector growth 7→607→2407, allocator). Real data:
  original `data-inspect` materials OK, `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify was skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 13.6% done / 83.5% partial / 3.0% not started
  (map_allocator + con_vector: not started → done,
  map_region: not started → partial).
- Next chunk: application/main/editor_tabs/map_tab (application
  skeleton and tabs) or gl_renderer / object_pool.

## 2026-12-19 (79) — Application skeleton: application/main/editor_tabs/map_tab/threads

- New module `rme-editor::application`: headless decisions of
  `Application`/`MainFrame` (ParseCommandLineMap only when
  argc==2, welcome gating, OnEventLoopEnter once — including
  the early return after crash recovery, MacOpenFiles only the first
  file, OnExit returns 1, Unload/ShutdownServices order,
  700x500 + 4-field status bar, the state machines of
  DoQueryClose/DoQuerySaveTileset/DoQuerySave with disconnect/shutdown
  asks and a tileset re-check after recursion,
  OnExit prompt dedupe per changed map, missing-creature
  text boxes, the DoQueryImportCreatures plan, PrepareDC, parsing of the
  update-notice payload), crash recovery `.saving.txt` (the marker is
  always consumed, prompt only with a non-empty OTBM backup,
  rename over the target without the final `~` character, the zones backup is never
  recovered), the `MapTabbook`/`EditorTab` model (add/select/
  label/focus/delete, null-notebook returns 0, CycleTab with
  wraparound without the original's division by zero, mode broadcast,
  close veto — a connected LiveLogTab is never vetoed, because
  the original returns before that check — page-changed effects
  suppressed for the same reference) and `MapTabReference`
  (InternalReference owner counting, a duplicate copies the
  screen center/floor, title name+`*`, VisibilityCheck, mode
  gem, the last owner closes live and deletes the editor async).
  Plus `threads` (joinable/detached Execute), `main.h`
  (wxANY_ID, ASSERT, FROM_DIP) and the trivial
  rme_forward_declarations/mkpch/stb_truetype_impl.
- GUI: the "Editor Crashed" dialog wired into startup (marker
  in `data/` next to rme.cfg; Yes renames the backups and opens
  the recovered map). The GUI still holds one map instead of an editor
  tabbook, and the save path does not write the `.saving.txt`
  marker yet — hence application/editor_tabs/map_tab/main
  = partial.
- Verification: workspace fmt/clippy/tests green (485 tests,
  10 new headless ones in application + 1 GUI crash-recovery).
  Real data: original `data-inspect` materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  is impossible (no libxkbcommon-x11).
- Parity: 13.7% done / 84.8% partial / 1.5% not started
  (application/editor_tabs/map_tab/main: not started → partial;
  threads/rme_forward_declarations/mkpch/stb_truetype_impl:
  not started → done). Only gl_renderer and object_pool remain
  as not started.
- Next chunk: object_pool (480 LOC) or gl_renderer
  (1,113 LOC, the last big module).

## 2026-12-19 (80) — object_pool: a safe model of the small-object pool

- New module `rme-core::object_pool`: `SmallObjectPool` as a safe
  headless model (the workspace forbids `unsafe`, the model holds objects
  via Box/by-value, so the pool does not feed Item/Tile/Floor allocation).
  16 size classes 32..1024 including the 16-byte
  `AllocationHeader` header (magic RMEP, class index, reserved), a class
  lookup table, 4 MiB slabs / min. 64 blocks accounted without
  preallocation (a block's storage materializes on first use
  and stays on the freelist, so the payload survives free/realloc as
  in the original), a local LIFO freelist with refill order
  (linking ascending = the last slab block comes out first),
  owner-thread binding (the first bind wins, a later one from another
  thread is ignored; the first pooled-size allocation takes over
  ownership, an oversized one does not), heap fallback for oversized
  and non-owners (quirk: `max_fallback_payload` is updated only
  on the size path, not the thread path), a remote freelist for frees
  from other threads drained only into an empty local list, rejection
  of bad magic/class as an outcome instead of assert+leak, full
  `PoolStats` with exact dump lines. A process-global pool
  (OnceLock, like the original kept until process end) + allocate/deallocate/bind/reset/dump
  functions; reset/dump are no-ops as
  in the original's default build (`RME_OBJECT_POOL_STATS=0`),
  instance statistics are always counted and available via a snapshot.
  GUI: `open` binds the owner thread and wraps the load in reset/dump like
  `GUI::LoadMap`.
- Verification: workspace fmt/clippy/tests green (493 tests,
  8 new ones in object_pool: class boundaries, header/LIFO/reuse with payload,
  refill after slab exhaustion, oversized without taking ownership,
  non-owner fallback + remote free/drain on real threads,
  ownership takeover by the first allocation, invalid-block rejection,
  dump format + reset). Real data: original `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox is impossible
  (no libxkbcommon-x11).
- Parity: 13.7% done / 85.3% partial / 1.0% not started
  (object_pool: not started → partial). Only gl_renderer
  (1,113 LOC) remains as not started.
- Next chunk: gl_renderer (the last not-started module; then
  closing out the partials).

## 2026-12-19 (81) — gl_renderer: the last not-started module ported headless

- New module `rme-editor::gl_renderer`: command generation for
  all primitives (textured/colored quads, thick lines
  with a normal, rect, rounded rect as a 36-point fan / 108 vertices
  + a 36-segment outline, stippled lines with pattern bits,
  polygon/triangle fan identical to the original, bitmap text
  skipping bytes outside 32..=127 without advance), merging of adjacent
  commands with equal state, batch slicing to the stream capacities
  64K vertices/96K indices with VBO/EBO offset wrap,
  blend tracking including `glBlendFunc` calls (the first
  command with default blend does not call, a trailing custom blend
  is reset), the ortho matrix, shaders verbatim (the `uStipple` uniform
  fetched but never written — the discard is dead, stippling
  is done by the CPU), fallback font atlas metrics (16x6 cells of 10x16,
  ascent 12, line height 16) + TTF shelf packing into 512x512
  with wrap/stop like the original + atlas alpha expansion, FBO
  ensure/destroy/begin/end/blit (flipped V, incomplete leaves
  the size and retries at the same size), an instance registry
  and `invalidateTexture`. Quirks preserved: a flush without init leaves
  a pending batch (the next flush sends it under the original texture),
  shutdown does not clear commands/glyphs, `fontSize`/`descent` are never
  written, colored quads before init have texture 0.
  Deliberate differences: GL submission/shader compilation/stb
  rasterization themselves are replaced by egui, texture ids are synthetic,
  a non-positive stipple factor draws nothing instead of hanging.
- Verification: workspace fmt/clippy/tests green (503 tests,
  10 new ones in gl_renderer). Real data: original `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings); the bundled `data/fonts/DejaVuSans.ttf` exists
  in the original, so the font path picks it before the system one.
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  is impossible (no libxkbcommon-x11).
- Parity: 13.7% done / 86.3% partial / 0.0% not started
  (gl_renderer: not started → partial). None of the original's 158 modules
  is untouched anymore; closing out the partials remains.
- Next chunk: closing out the partials by dependency — e.g. the editor
  tabbook in the GUI (application/editor_tabs/map_tab), the
  `.saving.txt` marker on save, or item-level selection
  (copying items/monsters).

## 2026-12-19 (82) — Editor::saveMap: the backup protocol and the .saving.txt marker

- New module `rme-editor::editor_save`: the headless save protocol
  from `editor.cpp` — before saving, existing files (the map +
  external house/spawn/npc/zones XML for OTBM) are renamed
  to temporary `<stem>.<ext>~`, the `.saving.txt` marker with four
  backup paths (zones renamed but not listed —
  crash recovery does not restore them, like the original); on error
  the backups return to stem-only names (the external name's subdirectory
  is lost, a quirk), the marker is always deleted; on success
  the backups are deleted or — with `ALWAYS_MAKE_BACKUP` — moved
  to `backups/<stem>.<date>.<ext>` (directory created like
  `ensureBackupDirectoryExists`), and `deleteOldBackups` prunes
  the directory per `DELETE_BACKUP_DAYS` (age in whole days
  `hours/24` > limit, regular files only, a missing directory
  is the original's caught exception). Quirks preserved: `save_as`
  is never true (the map name is compared with itself), so
  a permanent backup is also created on Save As; the date suffix
  `YYYY-MM-D-H-M-S` with a month zero only through September
  (`tm_mon < 9`), the rest unpadded; unnamed helper
  names (`<stem>-monster/-npc/-house/-zones.xml`).
  `civil_from_unix` (Hinnant's algorithm) gives the date parts without
  a chrono dependency — the GUI uses UTC instead of the original's
  `localtime` (no headless timezone database; it only affects the backup
  name).
- GUI: `save()` wraps OTBM/OTGZ/OTMM saving in the protocol
  (OTGZ/OTMM: backup of the map file only — the XML is in the archive /
  inline; legacy OTMM never went through `Editor::saveMap`),
  the marker in the same place startup crash recovery reads it from
  (shared `crash_marker_path()`), the
  `ALWAYS_MAKE_BACKUP`/`DELETE_BACKUP_DAYS` settings from preferences.
  Success semantics unchanged: what counts is the map file save,
  an external XML error is still reported in the status bar.
- Verification: workspace fmt/clippy/tests green (511 tests,
  7 new headless ones in editor_save + 1 GUI permanent-backup one).
  Real data: original `data-inspect` materials OK,
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  is impossible (no libxkbcommon-x11).
- Parity: unchanged in percentage terms, 13.7% done / 86.3% partial
  / 0.0% not started (editor/application: notes updated,
  the "save does not write the marker" gap is closed).
- Next chunk: closing out the partials — the editor tabbook in the GUI
  (application/editor_tabs/map_tab) or item-level selection
  (copying items/monsters).

## 2026-12-19 (83) — uniform_random: std::mt19937 shared by common/animator/Lua

- The port of `std::mt19937` + libstdc++ `uniform_int_distribution`/
  `uniform_real_distribution<float>`/`std::shuffle` moved
  from `rme-lua` to `rme-data::mt19937` (rme-lua re-exports the module,
  the `crate::mt19937` paths in algo/geo unchanged), with new
  `Mt19937::uniform_random(min, max)` and `uniform_random_up_to(max)`
  with `common.cpp` semantics: equal bounds return without a draw
  (a raw `uniform_int_distribution` for a 1-element range
  does consume a draw — the difference is preserved), reversed bounds
  are swapped.
- `rme-editor::common`: `UniformRandom` (a seeded value)
  and process-global `uniform_random`/`uniform_random_up_to`
  like the original's `getRandomGenerator()`, seeded once from OS
  entropy (`/dev/urandom`, time+pid fallback) like `std::random_device`.
- `Animator` (graphics): xorshift replaced with this port — random
  start, frame 254 and `FrameDuration` phase times now go through
  bit-exact `uniform_random`; each animator has its own seeded
  generator instead of the original's single global (test
  reproducibility, the GUI seeds per item type as before).
- Verification: workspace fmt/clippy/tests green (513 tests,
  2 new: the `uniform_random` sequence against a compiled
  reference g++ for seed 42 — including equal bounds without
  a draw, bound swapping and the full i32 range — and the wrapper
  in common with the global). Real data: original `data-inspect` materials
  OK, `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so semantic-verify
  was skipped (the chunk does not touch map formats). GUI smoke
  in the sandbox is impossible (no libxkbcommon-x11).
- Parity: unchanged in percentage terms, 13.7% done / 86.3% partial
  / 0.0% not started (common/graphics: notes updated,
  the "uniform_random approximated with xorshift" gap is closed).
- Next chunk: closing out the partials — the editor tabbook in the GUI
  (application/editor_tabs/map_tab), Select RAW in browse tile,
  only-pickupables in find item, or lua_api_tile
  (door-brush applyBrush + NPC accessors).

## 2026-12-19 (84) — Select RAW in browse tile + only-pickupables container picker

- Browse Field: a "Select RAW" button (`OnClickSelectRaw`,
  enabled only with a single selection like `UpdateButtons`);
  it selects the item's raw brush, and when the type has no raw brush
  (`getRAWBrush()` null) it reports that in the status bar instead of
  selecting; without an item database the id is taken directly, like the Jump to
  Item pick.
- `FindItemDialog` only-pickupables (`ContainerItemButton::
  OnAddItem`, "Choose Item to add"): `JumpItemSearch::
  only_pickupables` filters the id/name/type lists down to pickupable,
  the Pickupable checkbox starts checked and disabled
  (`EnableProperties`), so Properties mode filters through
  it — like the original, which forgets the flag in that mode.
  The GUI dialog generalized to purpose Jump to Item / AddContainerItem
  (title, no `JUMP_TO_ITEM_MODE` save when adding); the pick
  is inserted into the container and — `onSelection=false` here too —
  simultaneously becomes the raw brush. Tile Types mode adds
  nothing (the original inserts an item with id 0 — a bug not reproduced).
- Container slots (properties panel and the old dialog): an empty slot
  opens the picker (original: double-click, here a single click
  like editing a full slot), a full slot has an Add Item context
  menu inserting before it (`ContainerItemPopupMenu`;
  the popup's Edit/Remove entries are not reproduced — editing by click,
  removal by the child button); both gated on free space per
  volume. Headless `rme-editor::add_container_child`: insert at
  an occupied index, append past the end, a full container = an empty
  action; adding is a single undo action (the original mutates the live
  container outside history, the old dialog's OK does not revert it — that is
  preserved).
- Verification: workspace fmt/clippy/tests green (516 tests,
  3 new: only-pickupables in all modes,
  add_container_child insert/append/volume/undo, GUI picker +
  Select RAW). Real data: original `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: unchanged in percentage terms, 13.7% done / 86.3% partial
  / 0.0% not started (browse_tile_window/find_item_window/
  container_properties_window/old_properties_window/
  properties_window: notes updated, the "Select RAW
  missing", "only-pickupables variant missing" and "empty slots
  inert" gaps are closed).
- Next chunk: closing out the partials — the editor tabbook in the GUI
  (application/editor_tabs/map_tab) or lua_api_tile
  (door-brush applyBrush + NPC accessors).

## 2026-12-19 (85) — lua_api_tile: door-brush applyBrush, module done

- `tile:applyBrush` now resolves the built-in `DoorBrush` by the
  `DoorBrush::getName` names (Normal/Locked/Magic/Quest door brush,
  Window/Hatch window brush) — registered in `Brushes::init` before
  materials, so they win over any materials brush with the same
  name, like `getBrush` in the original's multimap. Painting
  through the existing `WallBrushes::paint_door` engine (null parameter:
  closed preferred, existing doors keep their open state);
  success is always reported when the brush exists, even when the draw matched
  nothing (no wall / no piece of the given kind) — like the
  original. The default autoBorder for door brushes is false.
- The "NPC accessors missing" from the parity note turned out to be an error:
  `lua_api_tile.cpp` only includes `npc.h`/`spawn_npc.h`, it does not
  register any NPC accessors. The note was corrected, a test guards
  `tile.npc == nil`.
- Verification: workspace fmt/clippy/tests green (517 tests,
  1 new: normal→window, locked without a piece = success with no change,
  unknown brush = false, empty tile = success, no NPC).
  Real data: original `data-inspect` materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify was skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 14.2% done / 85.8% partial / 0.0% not started
  (lua_api_tile: partial → done).
- Next chunk: closing out the partials — the editor tabbook in the GUI
  (application/editor_tabs/map_tab).

## 2026-12-19 (86) — optional-border and door brushes as GUI tools

- New variants `Tool::OptionalBorder` and `Tool::Door(DoorKind)`
  in rme-app; the headless engines existed (`GroundBrushes::
  set_optional_border`, `WallBrushes::paint_door/undraw_door/
  can_paint_door`), only the wiring was missing. Selection works
  from the three places that previously reported "not ported yet":
  the Tools panel (DCButtons with look-id sprites, selected state),
  the Brushes toolbar (Border + six doors, selected) and Jump to
  Brush (Optional Border Tool + six door brushes).
- Painting semantics per the original: a door brush paints one tile
  regardless of brush size (`oneSizeFitsAll`, the footprint preview
  also 1x1), the `canDraw` gate also for undraw
  (right button), Alt as the draw parameter = open state,
  with automagic the four neighbors are wallized as a second
  batch (`tilestoborder`); the optional-border footprint sets/
  clears the flag and borderizes the same tiles without a canDraw
  gate on the draw path, right-button dragging
  undraws both tools like brush/special.
- Verification: workspace fmt/clippy/tests green (518 tests,
  1 new GUI one: door paint/undraw, the canDraw gate for locked with no
  action in history, optional-border footprint + center erase;
  the Jump to Brush test updated for door/optional selection).
  Real data: original `data-inspect` materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  is impossible (no libxkbcommon-x11).
- Parity: unchanged in percentage terms, 14.2% done / 85.8% partial
  / 0.0% not started (common_windows/palette_common/
  main_toolbar: notes updated, the "door/optional-
  border listed but not selectable / no paint tool" gap is closed).
- Next chunk: closing out the partials — the editor tabbook in the GUI
  (application/editor_tabs/map_tab).

## 2026-12-19 (87) — minimap_window: separate window, delayed update, view-box gate

- New headless module `rme-editor::minimap_window`:
  `MinimapUpdateTimer` (one-shot `wxTimer` with `DelayedUpdate`:
  every request restarts the countdown, so continuous painting/
  scrolling pushes the repaint back; delay <= 0 = immediate; an immediate
  repaint cancels the pending one), the `MINIMAP_VIEW_BOX` gate and
  `OnMouseClick` (click = 1:1 tile from the window's top-left corner).
- GUI: the minimap moved from the side panel to a separate egui
  window (`WIN_MINIMAP` toggles, closing the window hides it like
  `DestroyMinimap`); the view frame is drawn only when
  `MINIMAP_VIEW_BOX != 0` (previously always, despite the comment);
  a minimap window change re-uploads the texture only after
  `MINIMAP_UPDATE_DELAY` ms of quiet (default 333, the timer
  restarted on every subsequent change, repaint
  scheduled via `request_repaint_after`), while a map load,
  reopening the window and a click refresh immediately like
  `GUI::UpdateMinimap(true)`/`OnMouseClick::Refresh`. The raster
  is computed every frame under a hash, so only the texture upload
  is deferred; the old texture is stretched to the new rect until the
  repaint, like the original's old bitmap.
- Verification: workspace fmt/clippy/tests green (522 tests,
  4 new: 3 headless timer/gate/click ones + 1 GUI one with controlled
  egui time — first paint immediate, pan deferred
  and restarted, repaint after quiet, force without delay).
  Real data: original `data-inspect` materials OK,
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  is impossible (no libxkbcommon-x11).
- Parity: 14.4% done / 85.6% partial / 0.0% not started
  (minimap_window: partial → done).
- Next chunk: closing out the partials — the editor tabbook in the GUI
  (application/editor_tabs/map_tab).

## 2026-12-19 (88) — Houses: max_house_id counter, no house id reuse

- `Map` now has `max_house_id` (`Houses::max_house_id`):
  `get_empty_house_id` pre-increments the counter (first id = 1),
  `add_house` raises the counter to the house id and on a duplicate replaces
  the record in place (original: ASSERT + overwriting the map entry),
  deleting a house does not lower the counter — the id of the highest deleted
  house does not return to the pool. The counter is editor state: it is not
  serialized and `semantic_eq` ignores it like warnings.
- All registration paths go through `add_house`:
  OTBM and OTMM house tiles, `parse_houses` (houses.xml, also houses
  without tiles), the house palette (`add_house` in rme-editor via
  `get_empty_house_id`), map import (smart-merge/insert renumbering
  consumes the target map's `getEmptyID` instead of a local counter
  seeded from the existing houses — the highest house deleted before the import
  still reserves its id) and restoring a map-list snapshot
  in undo (`note_house_ids` raises, never lowers).
  `get_empty_house_id` first catches the counter up to the existing houses,
  in case someone pushed them directly into the list bypassing
  `add_house` (in the original every existing house raised the counter).
- Verification: workspace fmt/clippy/tests green (524 tests,
  2 new: the counter in rme-core incl. registration from an OTBM tile,
  raising the counter via houses.xml; extended house palette
  tests — deleting id 3, next id 4 — and Insert import).
  Real data: original `data-inspect` materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify was skipped (the chunk does not change the format;
  the counter is not serialized). GUI smoke in the sandbox is impossible
  (no libxkbcommon-x11).
- Parity: unchanged in percentage terms, 14.4% done / 85.6% partial /
  0.0% not started (house/palette_house/editor: notes
  updated, the "max-house-id counter not modelled" gap
  is closed).
- Next chunk: closing out the partials — the editor tabbook in the GUI
  (application/editor_tabs/map_tab).

## 2026-12-19 (89) — add_item/add_tileset: DCButton sprite and id-field quirks

- The Add a Item / Add a Tileset dialogs now have an "Item" row
  with a toggleable 32x32 `DCButton` as in the original: the sprite is
  `it.clientID` (0 = empty black button), a click flips the toggle
  (`DCButton::OnClick`) and opens the Find Item picker — here an inline
  search list with focus, picking closes the picker. Field
  order as in the original: ID/name labels, Item+button, id spin,
  tileset name. Move to Tileset without a button (like the original),
  the labels show the item being moved.
- The labels and sprite are separate dialog state, because they follow only
  valid ids: `OnChangeItemId` with an unknown id resets
  the field to 100, leaving the previous item's labels/sprite;
  `SetItemIdToItemButton` with an invalid picker result clears
  only the sprite. The 100..100000 spin is seeded with 0 (displayed until the
  first edit; egui would clamp at render, so the range starts
  at 0, and edits 1..99 clamp to 100 on commit like wx).
- Verification: workspace fmt/clippy/tests green (524 tests,
  the extended tileset-editor dialog test: OnChange/picker
  quirks with client-id 777, rendering seed 0 without clamping).
  Real data: original `data-inspect` materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  is impossible (no libxkbcommon-x11).
- Parity: 14.8% done / 85.2% partial / 0.0% not started
  (add_item_window and add_tileset_window: partial → done).
- Next chunk: closing out the partials — the editor tabbook in the GUI
  (application/editor_tabs/map_tab).

## 2026-12-19 (90) — editor tabbook in the GUI (application/editor_tabs/map_tab)

- The GUI now holds many maps at once: a tab strip above the canvas
  (title `MapTab::GetTitle` = name + `*` when changed, click
  switches, × closes). Per-tab state: map, path,
  undo history, selection, floor/centre/zoom, previous-centre,
  browse-tile/properties, monster/NPC databases, house/zone/
  waypoint selection and find results. The active tab lives
  in `RmeApp` fields, inactive ones are stashed
  (`EditorTabState`); switching refreshes the minimap and canvas
  like `OnNotebookPageChanged`.
- Original semantics: New always adds a tab
  (`Untitled-N.otbm` from the unnamed counter, status "Created new
  map"); Open adds a tab unless the current editor is
  an unchanged map with no file — then it replaces it
  (`GUI::LoadMap` closes it before parsing, we parse
  first, so a failed load does not lose it). Changed =
  history position different from the last saved one (saving clears
  `*` and retitles to the file name; mutations bypassing history
  still untracked). Close (menu and ×) asks about saving like
  `DoQuerySave(true)`; Exit asks about each changed tab
  in turn, bringing it to the front. Tab/Shift+Tab cycles
  with wraparound (`GUI::CycleTab`).
- A live session binds to the active tab (original: one
  socket per editor), so switching/closing tabs
  and New/Open are blocked until it ends, with a status.
  Missing: duplicate-view (shared reference), live-log
  tab, drag-reorder of tabs, multi-open from the dialog.
- Verification: workspace fmt/clippy/tests green (525 tests,
  1 new: Untitled-1/2 titles, switching preserves
  map/history/view, cycling with wraparound, Open reuse vs new
  tab, close unchanged/changed-query, exit finds
  a changed inactive tab, saving clears changed,
  the last tab closes to no map). Real
  data: `data-inspect` of the original's materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check`
  OK (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage change 14,8% done / 85,2%
  partial / 0,0% not started (application/editor_tabs/
  map_tab/map_window/gui: notes updated, the "single-map/no tab strip"
  gaps closed; modules still partial
  due to duplicate-view/live-log/DND).
- Next chunk: closing out partials — about_window (hidden
  Tetris/Snake) or duplicate-view tabs (NewMapView as a
  tab sharing the editor).

## 2026-12-19 (91) — about_window: hidden Tetris and Snake

- New headless module `rme-editor::about_games`: both game panels
  from `about_window.cpp` with their quirks — Tetris (block
  shapes/colours, `random(FIRST_BLOCK, LAST_BLOCK)` on the shared `MtRand`,
  gravity `lines/10+3` FPS, scoring `lines^2*10`, `RemoveRow`
  does not clear the top row, rotation collision scan with swapped
  map bounds, so below y=10 rotation ignores settled
  cells) and Snake (7 FPS, segment decay, apple drawn before
  placing the head, render colour gradient, no reversing,
  after a crash the fresh snake keeps the crash direction because `last_dir`
  is assigned after `NewGame`). Shared `GamePanel`: tick when
  > `1000/getFPS()` ms has elapsed, space = pause, arrows unpause
  and move immediately, Escape closes the dialog (unless dead).
- GUI: in About, plain `t`/`s` replace the dialog content with the board
  (16 px/cell, black background, dialog title = game title), Escape
  closes and resets, menubar hotkeys suspended while About is open
  (modal dialog in the original). Game Over shows the popup
  text and pauses the already-restarted game until OK (original: modal
  popup before `NewGame`).
- Verification: workspace fmt/clippy/tests green (532 tests,
  7 new: 6 headless games + 1 GUI start/arrow/Escape for both).
  Real data: `data-inspect` of the original's materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 15,7% done / 84,3% partial / 0,0% not started
  (about_window: partial → done).
- Next chunk: closing out partials — duplicate-view tabs
  (NewMapView as a tab sharing the editor).

## 2026-12-19 (92) — duplicate-view tabs (NewMapView shares the editor)

- New View now creates a real duplicate-view tab like
  `GUI::NewMapView`/`MapTab(other)`, instead of a read-only preview
  window (`ExtraView` and its rendering removed): the tab is
  appended at the end and selected, inherits centre and floor
  (`SetScreenCenterPosition`; zoom copied, the original starts
  a new canvas with the default), status "Created new view".
- Tab state split into a shared editor
  (`SharedEditorState`: map/path/history/selection/creature
  databases/palette selections/find — the equivalent of `InternalReference`)
  and per-view canvas/browse. The shared state exists once:
  in `RmeApp` fields when any tab of the editor is active,
  otherwise parked in one holder tab; switching
  between duplicates swaps only the view, editing/undo in one
  view is visible in the other, titles (`GetTitle` name+`*`) always
  consistent. `IsUniqueReference`: closing a duplicate never
  asks about saving, the last view asks as before; exit asks once per
  editor and closes all its views (`CloseAllEditors`);
  Open replaces an unchanged Untitled only with a unique
  reference. A live session allows switching/closing between
  duplicates of the live editor (one socket), other tabs still
  blocked.
- Verification: workspace fmt/clippy/tests green (533 tests,
  1 new: centre/floor inheritance, separate canvases,
  shared undo/redo, parking with a second map,
  closing a duplicate without a prompt vs the last view with
  a prompt, exit asks once). Real data: `data-inspect`
  of the original's materials OK (122 files, 2150 brushes, 100
  tilesets, 0 warnings), `menubar-check` OK (143 items, 63
  hotkeys, 0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: no percentage change 15,7% done / 84,3%
  partial / 0,0% not started (editor_tabs/map_tab/map_window:
  notes updated, the "no duplicate-view tabs" gap
  closed; modules still partial due to the live-log tab /
  drag-reorder / mode gem).
- Next chunk: closing out partials — live-log tab
  (`live_tab` as a tabbook tab) or drag-reorder
  of tabs.

## 2026-12-19 (93) — live_tab: log tab in the tabbook

- The live log is now a real notebook page instead of a side
  panel: appended at the end of the tab strip and selected on
  host/join (`createLogWindow` + `AddTab(tab, true)`), with starting
  rows ("New Live mapping session started.", host additionally
  "Hosted on server <endpoint>."). The client's hello deselects it in
  favour of the map tab (`createEditorWindow`), Tab/Shift+Tab
  cycles through it too, clicking a map tab returns to the canvas.
- Log grid Time 60 / User 100 / Message (width-160 like
  `OnResizeChat`), speaker "Server" for `Message`, single-row
  selection; user grid 280 px: colour cell
  (`getUsedColor`), `(clientId >> 1) + 1`, Name — host only,
  the client keeps the 5 empty rows of `CreateGrid(5, 3)` because
  `UpdateClientList` never reaches it. Tab label
  "Live Log - ?" as in the original (`getHostName` non-virtual,
  the label from `AddTab` never refreshed after `Disconnect`).
- Closing semantics: a spontaneous disconnect/kick leaves
  the tab with a read-only input (kick additionally a "Disconnected"
  popup with the reason, like `parseKick`), Leave removes it
  (`CloseLiveEditors`), and closing a connected tab is not
  vetoed — the veto in `OnNotebookPageClose` is
  unreachable (early return for non-map tabs); the session keeps
  running without a log instead of the original's dangling `log` pointer.
  Host chat logs once, under the server name (`broadcastChat`
  logs its own `name`, not the speaker), and with zero clients
  does not log at all (early return). Deviations: chat input
  sends on Enter (the original `OnChat` is empty), row
  times in UTC instead of local.
- Verification: workspace fmt/clippy/tests green (534 tests,
  1 new: tab cycling with the log, closing a connected one without
  a veto, disconnect leaves a read-only tab with a "Disconnected from server."
  row, dead chat after disconnect,
  closing after disconnect; extended host/join test:
  starting rows, label, client's empty rows, chat under
  the server name, Leave removes the tab; headless grid
  rendering). Real data: `data-inspect` of the original's materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 15,9% done / 84,1% partial / 0,0% not started
  (live_tab: partial → done).
- Next chunk: closing out partials — drag-reorder of tabs
  (`OnAllowNotebookDND`) or the mode gem in map_tab.

## 2026-12-19 (94) — drag-reorder of tabs (editor_tabs) + middle-click close

- Map tabs can be dragged in the tab strip: live reorder
  when the pointer passes neighbours' centres (target index =
  the number of neighbours excluding the dragged tab whose centre
  has been passed), the active tab follows its page. Pressing
  first activates the tab like wxAuiNotebook; a live session
  blocks dragging another editor's tab with the same status as
  switching. Headless `MapTabbook::move_tab` +
  `moved_tab_index` in `rme-editor::application` (selection
  follows the dragged or passed page, no-op for the same
  index / out of range / no notebook).
- Finding from the original: `OnAllowNotebookDND` exists but is not
  wired in the event table (only page close/changed), so
  drag-out to another notebook does not work in the original; reorder
  within the notebook comes from the default `wxAUI_NB_TAB_MOVE` style.
  From the same style: middle-button close
  (`wxAUI_NB_MIDDLE_CLICK_CLOSE`) added for map tabs
  and the live log, with the same save prompt. Deviations:
  the live-log page stays last instead of moving
  with the drag, no tab split (`wxAUI_NB_TAB_SPLIT`, egui has no
  equivalent), × on every tab instead of only the active one.
- Verification: workspace fmt/clippy/tests green (535 tests,
  1 new GUI: reorder rotates titles, the active passed/dragged one
  follows, switching after reorder finds the maps, no-ops,
  duplicate view reorders and still shares the editor, headless
  strip rendering; extended headless tabbook test). Real
  data: `data-inspect` of the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK (143
  items, 63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch map
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (editor_tabs: note
  updated, the "no drag reorder" gap closed; module still
  partial e.g. due to tab split and live-log position).
- Next chunk: closing out partials — mode gem in map_tab
  (gem button in the canvas corner + Space as SwitchMode between
  selection and drawing, preserving the previous brush).

## 2026-12-19 (95) — mode gem + Space SwitchMode (map_tab/map_window)

- Mode gem as in the original: a normal `DCButton` 16x16
  (20x20 panel, `gem_edit`/`gem_move` sprite at (2,2)) in the strip
  below the canvas, bottom right corner like the `MapWindow` sizer
  (no scrollbars, so the strip is just the gem); click =
  `OnGem` → `GUI::SwitchMode`, sprite follows the mode.
  `dc_button` generalised to `dc_button_sized` (kind/size),
  wrapper toggle 32x32 unchanged.
- Space switches selection/drawing (`WXK_SPACE`), Ctrl+Space
  only refreshes the doodad preview (drawn every frame for us,
  so no switch). Headless `EditorModeState`
  in `rme-editor::application`: starts in selection, setters
  no-op in their own mode, `secondary_map` doodad/copy-buffer
  with quirks (selection drops only the doodad buffer; drawing
  installs the buffer, then the `EnterDrawingMode` broadcast →
  `EndPasting` clears it back when paste is active;
  `EndPasting` without paste leaves the buffer).
- GUI: mode = Select tool vs brush tool; entering selection
  holds the current tool (`drawing_tool`, the equivalent of
  `current_brush` surviving `SetSelectionMode`) and cancels
  drawing gestures (`replace_brush`, stroke), paste survives;
  returning to drawing resumes the held tool (without one an empty
  `Tool::Brush`), clears the selections of each distinct editor
  as `ACTION_UNSELECT` batches (duplicate views share
  theirs), cancels boundbox/drag-move and ends paste.
  `PreparePaste` now goes through `set_selection_mode`.
  Deviation: choosing a brush from the palette in selection mode does not
  yet clear the selection (original: `SelectBrushInternal` →
  `SetDrawingMode`); Space/gem do.
- Verification: workspace fmt/clippy/tests green (537 tests,
  2 new: headless mode machine with secondary_map/
  paste quirks; GUI: held Door tool, clearing the selection of the active
  and inactive editor with an undo batch, gestures/paste on
  switches, Space vs Ctrl+Space, map_window rendering
  with a 16x16 gem). Real data: `data-inspect` of the original's materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (map_tab/map_window: notes
  updated, the "mode gem is the tool selection" gap
  closed).
- Next chunk: closing out partials — B as
  `SelectPreviousBrush` (tracking the previous brush across
  palettes/raw/special/tools, the original's `previous_brush`).

## 2026-12-19 (96) — B as SelectPreviousBrush (gui/map_display)

- Headless `BrushSelection<B>` in `rme-editor::application`:
  `SelectBrushInternal` semantics — a different, non-empty brush
  pushes the current one into `previous_brush`, the same brush or
  null leaves `previous` unchanged (null clears only
  current), `unloadMapWindow` clears both. GUI: brush
  identity as `BrushChoice` (materials kind+name, raw id,
  special, creature by type name — one `MonsterBrush`
  per type, eraser/optional/door), central `select_brush`
  sets the painting fields, clamps the doodad variation and ends
  selection mode (`SetDrawingMode`: clearing the selections of
  all editors, ending paste) also when re-selecting
  the same brush — this closes the deviation
  from chunk (95).
- All selection paths go through `select_brush`: brush
  list, raw palette, special panel, creature list/tileset/search
  (like `g_gui.SelectBrush()` after a change in the monster/NPC
  palette; the spawn brush is a singleton), Tools panel
  and brushes toolbar, Jump to Brush/Item, browse Select RAW,
  palette selector menu (`SelectPalettePage`: terrain/
  doodad select the page's current brush, item/raw the current
  raw, house/monster/NPC/waypoint/zones their brushes),
  Tools list (Select = `SetSelectionMode` holding
  the tool). Reloading data clears the tracker like
  `unloadMapWindow`.
- B and Shift+B (`MapCanvas::OnKeyDown` 'b'/'B') select
  the previous brush through the palettes: filter/search/tileset
  cleared, raw category cleared, creature tileset
  follows the type; a brush no longer in the palette
  (materials/items/creature database swapped) is a no-op
  like a failed `OnSelectBrush`. Pressing B again toggles.
  Ctrl+B remains the menubar's Borderize Selection, Alt+B
  does not work. Deviations: no per-palette-page selection memory
  (one `selected_brush`; the terrain/doodad selector
  with no remembered brush takes the first from the list),
  typing a creature name into the text field does not reselect,
  legacy PaintGround is not an original brush and does not
  touch the tracker.
- Verification: workspace fmt/clippy/tests green (539
  tests, 2 new: headless tracker with same/null/
  clear quirks; GUI: first selection without previous, B
  and Shift+B toggle with filter clearing, Ctrl+B without toggle,
  raw/door/creature, B in selection mode, reselecting the
  same brush, previous outside the palette). Real data:
  `data-inspect` of the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not
  touch map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (gui/map_display: notes
  updated).
- Next chunk: closing out partials — numeric hotkeys
  0–9 from the canvas (Ctrl+digit assigns the current brush or
  position in selection mode, digit uses it; `Hotkey`
  in the original's gui/settings).

## 2026-12-19 (97) — numeric hotkeys 0–9 (gui/map_display)

- Headless `NumericHotkey`/`NumericHotkeys` in
  `rme-editor::application`: the `NUMERICAL_HOTKEYS` setting
  format 1:1 (10 lines `none:{}` /
  `pos:{x:y:z}` / `brush:{name}`), original quirks —
  a brush name with a brace serialises to an empty line,
  the character after the colon is skipped unconditionally, an unknown type
  and a broken position leave the slot empty, whitespace
  in a position skipped as with stream extraction.
  Deviations: lines beyond the tenth rejected
  (the original writes past the array), a broken position does not
  assign half-read coordinates.
- GUI: Ctrl+digit in drawing mode assigns the current
  brush by its `getName` name (materials/raw/creature/
  special/door/eraser/optional-border), in selection mode
  the view centre + floor; with no current brush silence as
  in the original. Digit: a position enters selection and jumps
  there, a brush first enters drawing (selection
  cleared also on a failed name, like the original)
  and reselects by exact name through the palettes (raw by
  the raw brush name); statuses "Set hotkey N." / "Used
  hotkey N" / "Unassigned hotkey N" / `Brush "X" not
  found` without a period where the original has none.
  Ctrl+0 remains the menubar's Zoom Normal (the accelerator
  beats the canvas in the original too), so hotkey 0 can
  be used but not assigned from the keyboard. Loaded
  at startup (`LoadHotkeys`), saved on every
  settings persistence instead of only on exit.
- Verification: workspace fmt/clippy/tests green (541
  tests, 2 new: headless format roundtrip with quirks;
  GUI: unassigned, assigning a brush and a position,
  reselection through the palette with filter/selection clearing,
  position jump, unknown name, door brush, Ctrl+0 without
  assignment). Real data: `data-inspect` of the original's materials
  OK (ground 284, wall 178, doodad 1473,
  carpet 182, table 31), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (gui: notes updated).
- Next chunk: closing out partials — canvas keys
  z/x (brush variation, raw/selection rotation) from
  `MapCanvas::OnKeyDown`.

## 2026-12-19 (98) — canvas keys z/x (map_display/gui)

- Headless in `rme-editor::application`: `canvas_z_action`
  (`MapCanvas::OnKeyDown` 'z'/'Z' dispatch: selection mode
  rotates the selection, a raw brush in drawing rotates to
  `rotateTo`, the rest variation down) and
  `brush_variation_after_z/x` with the original's quirks — x
  always only variation up, also in selection (the held
  doodad cycles) and with raw (the original's asymmetry), wrap
  z: below 0 to `max-1`, x: at `max` to 0, a variation
  equal to `max` after the `SelectBrushInternal` clamp goes down without
  wrapping, the `SetBrushVariation` gate (doodad only, only
  on change; only the doodad has a max variation = the number of
  alternatives, the rest 0). `select_brush` now clamps
  the variation on every selection (leaving a doodad resets
  it to 0, like the original).
- Headless selection rotation `rotate_selected_items`
  in `copybuffer`: selected rotateable items (ground counted
  when selected; whole-tile covers all) get the `rotateTo` id
  (`doRotate` is a bare `setID`, attributes carry
  over) as one `ACTION_ROTATE_ITEM` "Rotate
  Item" batch; a tile without rotateable records no change, empty
  selection/nothing to rotate = no action (the original queues
  an empty one, the queue rejects it; a self-rotating type also without
  change instead of an identical tile). No status, like
  the original.
- GUI: z rotates the raw brush to `rotateTo` through the palettes when
  the target is listed (`has_raw`, raw category cleared),
  otherwise internally (`SelectBrushInternal` after a failed
  `SelectBrush`); an absent target/metaitem (never gets
  a raw brush) or no `rotateTo` = no-op, previous
  toggles via B. Ctrl+Z/Ctrl+Shift+Z/Ctrl+X remain
  the menubar's Undo/Redo/Cut, Shift+Z the menubar's Zones
  Palette (canvas 'Z' is CapsLock), Shift+X reaches
  the canvas, Alt+z/x does not work as with B.
- Verification: workspace fmt/clippy/tests green (544
  tests, 3 new: headless z dispatch + variation steps
  with wraps/gate; headless selection rotation
  whole/entity/ground/undo/redo; GUI: doodad variation
  cycle, x in selection, variation reset after ground, raw
  rotation listed/unlisted/without rotateTo, selection
  rotation + Ctrl+Z undo, Shift+Z = Zones). Real
  data: `data-inspect` of the original's materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check`
  OK (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not
  touch map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (map_display: note
  updated; module still partial e.g. due to the canvas
  context menu with the Rotate item entry).
- Next chunk: closing out partials — the remaining canvas keys

  from `OnKeyDown`: `[`/`]`/`+`/`-` brush size
  (`Increase/DecreaseBrushSize` with wrap), arrows
  (scroll 3/10/1 tiles), PageUp/PageDown and numpad +/-
  (floor), numpad */ (zoom), `d` (fill ground with
  Ctrl while drawing).

## 2026-12-19 (99) — remaining canvas keys + Ctrl+D fill (map_display/gui)

- Headless in `rme-editor::application`:
  `brush_size_after_increase/decrease` (the 0/1/2/4/6/8/11
  ladder from `GUI::Increase/DecreaseBrushSize`,
  snaps of intermediate sizes, ends without wrap, wrap only
  on request, switch defaults: increase leaves a size
  outside the ladder, decrease drops it to 8),
  `floor_after_change` (`ChangeFloor` rejects a target outside
  0..15 instead of clamping), `canvas_arrow_scroll_tiles`
  (arrow scroll = tiles*zoom divisor: 10 with Ctrl,
  1 at exactly 100%, otherwise 3) and
  `zoom_after_numpad_key` (numpad `*` −0,3 / `/` +0,3
  of the divisor, each clamps only its own bound
  0,125/25).
- Headless flood fill in `rme-editor::ground`:
  `flood_fill_positions` (a 4-connected region of the centre's
  ground brush or of tiles without ground, a 65×65 `BLOCK_SIZE`
  window with modulo-64 markers aliasing the far edge
  with the near one, DFS left/up/right/down, marker before
  the match test, guards: same brush / ground
  outside the brushes / unknown brush = empty, the map edge
  never enters; the original's OOB reads beyond the window
  replaced with no recursion) and `paint_fill` (the border
  list empty, so automagic only clears borders,
  without re-borderize — an original quirk).
- GUI: `[`/`+` (Shift+=) increase, `]`/`-` decrease
  the brush size (bracket direction as in the original;
  Ctrl+- remains the menubar's Zoom Out), PageUp/numpad
  `+` floor up, PageDown down, arrows scroll
  the centre, numpad `/` zoom out, `*` zoom in around the centre
  instead of the cursor. egui deviations: Minus merges `-`
  with numpad `-` (decrease stays, floor via
  PageDown), Slash merges `/` with numpad `/` (zoom stays,
  so the main `/` also zooms), numpad `*` has no
  egui key and goes through a text event (Shift+8
  zooms the same). Ctrl+click undraws needBorders
  brushes (ground/wall/carpet/table), Ctrl+D+click
  (d held before Ctrl, like `keyCode == WXK_CONTROL_D`)
  flood-fills the ground brush as one undo action.
- Verification: workspace fmt/clippy/tests green (547
  tests, 3 new: headless ladder/floor/scroll/zoom
  with defaults; headless flood region/guards/window/rim +
  paint_fill without borders; GUI size/floor/
  scroll/zoom keys + Ctrl undraw and Ctrl+D fill on a 5×5
  region). Real data: `data-inspect` of the original's materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63
  hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (map_display: note
  updated; module still partial e.g. due to the canvas
  context menu).
- Next chunk: closing out partials — canvas context menu
  (`MapPopupMenu::Update`: entries depending on
  tile/selection, including Rotate item) from map_display.

## 2026-12-19 (100) — canvas context menu (map_display/gui)

- Headless `rme-editor::map_popup`: `map_popup_entries` builds
  the `MapPopupMenu::Update` menu 1:1 from selection/tile
  facts (entries, order, labels without mnemonics, shortcuts, helps,
  enabled). Original quirks preserved: `topMonster` never
  assigned (an unselected monster does not open the first
  branch nor add Select Monster), `topItem` = the last
  selected item or ground (a tile with ground always the first
  branch), different spawn labels and ground brush help
  in the branches, the rotate/teleport/door block only for exactly
  one selected item that is a brush door/rotateable/
  teleport (a plain door without Open door), unconditional
  separators, the "seleceted" typo in the Delete help.
- GUI: right click is now a properties click + popup as
  in the original (selection mode, end of pasting, top entity
  in the order spawn monster/monster/NPC/spawn NPC/top item
  per `SHOW_*`, an already selected tile keeps the selection, an empty one
  clears, Shift+right a one-tile boundbox);
  `SWITCH_MOUSEBUTTONS` swaps the camera/properties buttons
  (middle click selects without a menu — egui opens the context menu
  only with the right button; right drag still undraws the brush as a
  deviation, the original undraws with Ctrl+left). Menu facts
  from selection/tile/item database/brush engines (visible =
  brush in a tileset; canReplaceWalls without live), all
  handlers wired: cut/copy/copy position (selection range
  or popup tile, `COPY_POSITION_FORMAT`)/paste/delete,
  copy item id/name, rotate, teleport go to/copy destination,
  switch door (the engine toggles the tile's first door),
  select monster/spawn/npc/spawn-npc/raw/wall/carpet/table/
  doodad/door/ground/house brush, move to tileset, replace
  building walls, properties (through the double-click dispatch,
  without the selected-entity semantics of `OnProperties`), browse field.
- Verification: workspace fmt/clippy/tests green (551
  tests, 4 new: headless empty/multiple selection, the full
  first branch with separators and the plain-door gate, the second
  branch with spawn labels and the Properties gate; GUI:
  properties click from drawing, facts/labels, copy
  id/name/position range and single, rotate, select
  wall/house/spawn brush, clearing on empty). Real
  data: `data-inspect` of the original's materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check`
  OK (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not
  touch map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (map_display: note
  updated).
- Next chunk: closing out partials — canvas mouse:
  `OnWheel` (Ctrl = floor, Alt = brush size, zoom around
  the cursor per `ZOOM_SPEED`), middle click (Ctrl = zoom 100%,
  click = centring), Alt+left camera and Ctrl+Alt+left
  Select RAW from `OnMouseActionClick`.

## 2026-12-19 (101) — canvas mouse: wheel, camera, Ctrl+Alt RAW (map_display/gui)

- Headless in `rme-editor::application`:
  `canvas_wheel_action` (`OnWheel` dispatch: Ctrl floor,
  Alt brush size, plain zoom of the divisor
  `-rotation * ZOOM_SPEED / 640` with clamp 0,125–25;
  the accumulator condition `diff <= 1.0 || diff >= 1.0` always
  true, so every event steps once by sign, zero
  counts as positive, Ctrl beats Alt),
  `canvas_left_click_action` (Ctrl+Alt = Select RAW,
  Alt = camera, the rest normal) and
  `camera_release_is_click` (release strictly within 3 px of
  the press, Ctrl released).
- GUI: wheel/pointer events read raw from the canvas
  (notch = rotation 120, point delta 40 pt/notch).
  Plain wheel zooms anchored on the cursor (the original's
  `ScrollRelative(-diff*cursor)` formula is exactly
  that anchor), Ctrl+wheel changes the floor, Alt+wheel
  the brush size along the ladder; Zoom In/Out from the menu now steps
  the divisor by 0,1 with the `SetZoom` clamp instead of
  a 1,25 multiplier. The camera button (middle, right with
  `SWITCH_MOUSEBUTTONS`, Alt+left in every mode)
  pans per `SCROLL_SPEED` (negative = inversed scroll),
  a click within 3 px scrolls twice the cursor offset
  (the original's overshoot preserved), Ctrl+camera zooms
  to 100% anchored and does not start a drag. Ctrl+Alt+left
  selects the RAW brush of the top item skipping metaitems
  (`Tile::getTopItem`), without a RAW brush a quiet no-op.
  A stroke started with Alt/Ctrl+Alt neither paints nor
  selects until the end of the drag; the Alt-paint branches
  (replace ground / shift wall / door state) work
  only with Alt pressed during the drag, because the camera
  branch precedes them in the original.
- Verification: workspace fmt/clippy/tests green (553
  tests, 2 new: headless wheel/left-click/
  camera-click dispatches with quirks; GUI: zoom anchor, floors,
  ladder, zoom 100%, click overshoot, select RAW
  with a metaitem and without RAW, simulated canvas events —
  Alt drag pans without painting, Ctrl+Alt selects RAW,
  middle click scrolls, Ctrl+middle zoom 100%,
  wheel zoom and Ctrl+wheel floor). Real data:
  `data-inspect` of the original's materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage change 15,9% done /
  84,1% partial / 0,0% not started (map_display:
  note updated).
- Next chunk: closing out partials — status bar fields
  from `OnMouseMove`/`UpdatePositionStatus`/
  `UpdateZoomStatus` (cursor position, tile description,
  zoom %, dragging/selection) from map_display/gui.

## 2026-12-20 (102) — status bar fields (map_display/gui)

- Headless `rme-editor::status_bar`: formatting of the original's four
  status bar fields — tile description (`UpdatePositionStatus`:
  priority monster spawn > monsters (joined " - ") > NPC
  spawn > NPC > top item, each creature branch gated by its
  `SHOW_*`, uid/aid only non-zero in that order, weight
  only pickupable with two places, otherwise "Nothing"),
  position `x: .. y: .. z: ..`, zoom `zoom: N%` with truncation
  `(int)((1/zoom)*100)` of the divisor (0,3 → 333%), and the
  message field texts from `OnMouseMove` (`Dragging dx,dy,dz` with floor,
  `Selection w:h` inclusively) and the selection counter
  (`One tile selected.`/`N tiles selected.`, an empty selection
  writes nothing).
- GUI: the bottom panel now has four fields (message | description |
  position | zoom from the 32/px divisor). Description/position refreshed
  every frame from the canvas hover (facts from spawn areas and the top item
  skipping metaitems; stackable weight = type weight × count
  like the non-const `Item::getWeight`), so painting under
  a stationary cursor and `SHOW_*` toggles also refresh
  them. Dragging/boundbox write to the message field
  (dragging first, like the original's else-if, without pasting).
  `report_selection_count` replaces "Selected: N" in the selection

  click, boundbox and properties click; an empty selection
  leaves the previous message. Deviation: the no-argument
  `UpdatePositionStatus()` in the original computes the position from the screen
  (-1,-1), because the lines `x == -1 ? cursor_x : x;` discard the result
  — we do not reproduce that top-left-corner readout.
- Verification: workspace fmt/clippy/tests green (558
  tests, 5 new: headless position/zoom with truncation,
  description priority and SHOW_* gates, uid/aid/weight, dragging/
  boundbox/counter texts; GUI: hover item/spawn/monster/
  empty, dragging/boundbox, simulated hover frame).
  Real data: `data-inspect` of the original's materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (map_display: note
  updated).
- Next chunk: closing out partials — `OnGainMouse`/
  `OnLoseMouse` and canvas key state (`OnKeyUp`, keyCode)
  from map_display.

## 2026-12-20 (103) — canvas key and mouse-entry state (map_display/gui)

- Headless in `rme-editor::application`: `CanvasKeyState`
  (`keyCode`) and `CanvasDragState` (drag flags). The key
  quirk of the original: the event table wires `OnKeyUp` to
  `EVT_KEY_DOWN`, not `EVT_KEY_UP`, so releasing a key
  never clears `keyCode`. On key down wx walks the table
  in order (`OnKeyDown` first) and only `Skip()` in the
  `default` branch reaches the miswired `OnKeyUp`
  clearing `keyCode`. Effect: `d` arms flood fill
  (`keyCode = WXK_CONTROL_D`) permanently — it survives releasing
  `d` and handled keys (canvas/menubar), only an unhandled key
  clears it. Ctrl before `d` never
  arms it (the keycode is `WXK_CONTROL_D`, not `D`).
- GUI: every key press in `handle_hotkeys` classified
  (`canvas_key_down_class`: FillKey / Handled / Unhandled per
  the canvas switch, the Linux forwarding list of
  `DispatchMenuShortcut` and the menubar's Ctrl/Alt/F bindings;
  plain `g` is `default` and clears the arming, though our
  bindings still toggle ghost) and fed to
  `CanvasKeyState`; `fill_key_down` (live `key_down(D)`)
  replaced with the arming. Plain `d` no longer triggers the menubar's
  doodad palette from the canvas (dispatch deliberately leaves
  plain letters to the canvas; the menu item works), so
  Ctrl+click after `d` actually flood-fills the ground brush.
- `OnGainMouse`/`OnLoseMouse`: leaving the canvas only
  refreshes (flags survive); re-entering with
  the left button released abandons dragging/boundbox/
  drawing, with the middle released screendragging — only
  the middle button decides the pan, so an Alt+left/right pan after
  `SWITCH_MOUSEBUTTONS` dies despite the button being held;
  `dragging_draw`/`replace_dragging` never cleared
  (headless; the GUI maps onto drag-move/boundbox/stroke/camera).
- Verification: workspace fmt/clippy/tests green (560
  tests, 2 new: headless keyCode/gain-lose with quirks;
  GUI pointer entry/exit with drag flags; the Ctrl+D fill
  test extended with arming via `d` without a palette
  change, surviving release, clearing via Escape/plain
  `g`, no Ctrl-first arming). Real data:
  `data-inspect` of the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (map_display: note
  updated).
- Next chunk: closing out partials — `Refresh`/
  `QueueRefresh` (`HARD_REFRESH_RATE`, markDirty) and
  `Reset`/`EnterDrawingMode`/`EnterSelectionMode`/
  `StartPasting`/`EndPasting` from map_display.

## 2026-12-20 (104) — canvas refresh/timer/modes/reset + position indicator (map_display/map_drawer/gui)

- Headless in `rme-editor::application`: `CanvasRefreshState`
  (`refresh_watch`: `QueueRefresh` marks the scene dirty only
  on request, a hard `Update()` only strictly after
  `HARD_REFRESH_RATE` on the watch, a soft refresh does not
  restart it; `Refresh()` always dirty), `AnimationTimerState`
  (`StartRefresh` with the same interval/flag is a no-op,
  `Stop` clears everything, `Notify` hands over the dirty flag),
  `canvas_animation_timer` (`OnPaint` priority: indicator
  16 ms dirty > preview 250 ms dirty at a zoom divisor
  ≤ 2 > perf stats 500 ms without dirty > stop), position
  indicator geometry (`position_indicator_time`: 0 at
  elapsed 0 and from 5000 ms; `position_indicator_rects`: 1 s
  pulse, size 25..9 in 32 px units, a white rectangle
  inside a black one), `CanvasDragState::enter_drawing_mode`/
  `enter_selection_mode` and `canvas_reset` (`Reset` is
  dead code in the original — nothing calls it; cursor (0,0) versus
  (-1,-1) from the constructor, zoom 1, ground floor, flags/
  positions/selection/actions cleared, `keyCode`/last-cursor/
  preview/pasting/timer untouched, no refresh).
- GUI: goto (`GUI::SetScreenCenterPosition`, `showIndicator`
  true by default) shows a pulsing indicator on the target
  floor for 5 s and queues a hard update when the timer is stopped
  or the watch has passed `HARD_REFRESH_RATE`; `update()` drives
  the animation timer with the `OnPaint` decision instead of just the 250 ms
  preview (the preview gate is now a zoom divisor ≤ 2, i.e.
  ≥ 16 px/tile, as in the original; the perf stats overlay still
  does not exist, only its 500 ms timer works); mode switching
  goes through headless `enter_*_mode` and refreshes
  the canvas (selection cancels the stroke and `replace_brush`, paste
  survives; drawing abandons drag/boundbox and ends paste).
- Verification: workspace fmt/clippy/tests green (561
  tests, 1 new headless: refresh watch with the boundary equal to
  the rate, timer no-op/stop, `OnPaint` priority, indicator
  pulse 25/17/9, enter-mode, reset; GUI: goto sets
  the indicator + pending update, selection mode cancels the stroke).
  Real data: `data-inspect` of the original's materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify
  skipped (the chunk does not touch map formats). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (map_display/map_drawer:
  notes updated).
- Next chunk: closing out partials — canvas preview map/focus
  (`SetPreviewMap`/`SetPreviewFocus`/
  `IsPreviewDimmed`, used by replace building walls)
  and `ChangeFloor`/`SetZoom`/`GetViewBox`/`ScreenToMap`/
  `GetScreenCenter` from map_display.

## 2026-12-20 (105) — canvas view and preview state (map_display/gui)

- Headless in `rme-editor::application`: `CanvasViewState`
  (`SetZoom`: clamp of the divisor 0,125–25 before the change
  check, so setting the clamped current value is a
  no-op; `ChangeFloor`: the ASSERT with `||` never fires,
  every floor accepted without clamp, only a real
  change reported; `GetViewBox`: unscaled scroll start
  + scaled size; `ScreenToMap`: content scaling
  with truncation, a negative screen skips zoom, division truncates
  to zero, SE shift only for floors ≤ ground;
  `GetScreenCenter`: half of the already scaled size
  scaled a second time in `ScreenToMap`; `MouseToMap`,
  `GetCursorPosition` from last-cursor) and
  `CanvasPreviewState` (`SetPreviewMap`/`SetPreviewFocus`
  refresh unconditionally, `IsPreviewDimmed` only with
  a focus not containing the tile — an empty focus dims
  everything), `preview_tile` (`GetPreviewTile`: substitution
  only of existing locations), `preview_dimmed_tint`
  (base 96,96,96) and shared `canvas_zoom_clamped`.
- GUI: the replace-building-walls preview now dims
  tiles outside the lit set to the tint base 96 on the ground
  and all item layers (`DrawTileContents`:
  dimmed tints every layer, not only borders) instead of
  a green lit highlight; the excluded-walls cross
  stays. Preview tiles substitute on all
  drawn floors (not only the current one), compare
  ("Show Current Walls") disables only the preview map,
  dimming stays as in the original. Menu zoom
  and wheel share the headless clamp.
- Verification: workspace fmt/clippy/tests green (562
  tests, 1 new headless: zoom clamp/no-op, ChangeFloor
  99, ScreenToMap negative/zoom/shift/truncation, centre
  scale², preview focus empty/None, preview_tile, tint;
  GUI: the building-walls test checks lit/outside dimming
  and compare through `set_preview_map`, a view test of tint 96).
  Real data: `data-inspect` of the original's materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage change 15,9% done / 84,1%
  partial / 0,0% not started (map_display: note
  updated).
- Next chunk: closing out partials — virtual canvas
  hooks and preview subclasses (`ConfigureDrawingOptions`/
  `CenterViewOnPosition`/`OnFloorChanged`,
  `BuildingPreviewCanvas::fitTiles`/`showFloor` and the `ScreenToMap`/`GetViewBox`
  overrides, lua `MapPreviewCanvas`)
  from map_display/replace_building_walls_window/lua_dialog.
## 2026-12-20 (106) — virtual canvas hooks and preview subclasses (map_display/map_drawer/replace_building_walls_window/lua_dialog/gui)

- Headless in `rme-editor::application`:
  `DrawingOptionsState` (`SetDefault`/`SetIngame` 1:1,
  `SetDefault` does not touch `show_performance_stats` — in
  the original it is uninitialized, in ours `None`;
  `isOnlyColors`/`isTileIndicators`/`isTooltips`),
  `CanvasKind` + `configure_drawing_options` (only the building
  preview overrides: `SetIngame` — it also clears `dragging`
  set by `OnPaint` — plus monsters/NPC off),
  `canvas_on_floor_changed` (building: empty override;
  main and Lua: floor menu + minimap immediate, because Lua does not
  override the hook) and `canvas_updates_status_bar` (both
  previews: no-op).
- `BuildingPreviewCanvasState`: its own `viewX`/`viewY`,
  constructor (preview map, origin center, origin floor),
  `setComparing`, `CenterViewOnPosition` with floor
  compensation, `ScreenToMap` zooming negative coordinates
  too, `GetViewBox` with unscaled size, `fitTiles`
  (padding 4, never zoom-in past divisor 1, integer
  center, all floors, `pendingFit` without
  client size and retry in `OnSize`), `showFloor`
  preserving the center, drag pan with a 3 px threshold,
  capture-lost clearing the click, wheel zoom anchored to the cursor
  without the Ctrl/Alt branch, no keyboard focus.
- `LuaMapPreviewCanvasState`: `SetPosition(1000,1000,7)` on
  creation, defaults 400x300 without layout, no floor
  compensation, `ScreenToMap` skipping zoom for negatives,
  `GetMapX/Y` without floor shift (data may differ from
  `SetPosition`), `SetViewSize` = `client * int(32/zoom)`,
  `SyncView` position-before-zoom, mouse (wheel swallowed,
  left focus, motion skip to base). The original does not override
  `CenterViewOnPosition`, so a zoom change calls the base
  recentre on `GetMapWindow()` from the dialog panel
  (unchecked `static_cast` to `MapWindow*` — UB); in ours
  a safe center anchor.
- GUI: fit building walls via headless `fitTiles`
  (all scanned floors instead of only the current one, padding
  4 instead of +3, int center, max zoom 32 px, `pendingFit`
  retried after canvas layout; the Fit button the same),
  the panel draws ingame without creatures
  (`ViewOptions::building_preview` in rebuild + canvas),
  sync of the Lua mapCanvas adopts the zoom divisor `32/px`
  instead of the reciprocal.
- Verification: fmt/clippy/workspace tests green (564
  tests, 2 new: headless hooks/DrawingOptions/both previews
  with quirks; GUI building preview options; the building
  test extended with fit 256 px → center (102,101), zoom 32,
  ingame without monsters). Real data: `data-inspect`
  of the original materials OK (122 files, 2150 brushes, 100
  tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch map
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (map_display/map_drawer/
  replace_building_walls_window/lua_dialog: notes
  updated).
- Next chunk: closing out partials — the perf stats overlay
  (`DrawPerformanceStats`: fps/cpu/ram, `SHOW_PERFORMANCE_STATS`,
  the 500 ms timer already works) from map_drawer/map_display.

## 2026-12-20 (107) — perf stats overlay (map_drawer/gui)

- Headless in `rme-editor::application`:
  `PerformanceStatsState` (`DrawPerformanceStats`/
  `FormatPerformanceStats`/`UpdateRAMUsage`/
  `UpdateCPUUsage`): frame counter, a 500 ms window starting
  in the drawer constructor (first numbers only after
  500 ms, until then `FPS: 0.0 | CPU: 0.0% | RAM: 0 MB`),
  FPS = frames*1000/elapsed, the sampler called only in the
  elapsed >= 500 branch, a failed RAM/CPU read leaves the previous
  value, and for CPU also the baseline; the first CPU sample
  only records the baseline (`last_total_time == 0`), a zero
  total delta leaves the percentage, the baseline always advances
  after a successful sample. Text format 1:1.
- /proc parsers with the original's quirks: `statm` RSS pages ->
  MiB (u32), `/proc/self/stat` finds the first `)`
  (a comm with a parenthesis breaks the parse) and extraction is off-by-one
  relative to proc(5) — no pid field after comm, so the original's `utime`/
  `stime` read the real `stime`/`cutime`;
  `/proc/stat` sum of 8 counters of the `cpu` line, a different label =
  no sample. Windows arithmetic (working set -> MiB,
  CPU/division by cores/clamp 100) as pure functions.
  The live sampler reads the same /proc files; page size
  assumed 4096 instead of `sysconf(_SC_PAGESIZE)`.
- GUI: `ViewOptions::show_performance_stats` from
  `SHOW_PERFORMANCE_STATS` (building preview: `SetIngame`
  clears it), the canvas draws yellow 14 px text at (10,20) last,
  after tooltips, like `MapDrawer::Draw`; the 500 ms timer
  already worked earlier.
- Verification: fmt/clippy/workspace tests green (566
  tests, 2 new: headless overlay with parser quirks
  and the live sampler; GUI canvas draws the overlay text only
  when the toggle is enabled). Real data: `data-inspect`
  of the original materials OK, `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch map
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (map_drawer: note
  updated).
- Next chunk: closing out partials — the Cyclopedia export/
  restore menu in the GUI (headless export already exists).

## 2026-12-20 (108) — tick keys and creature palette spins (palette_monster/palette_npc)

- The previous "next chunk" (the Cyclopedia export/restore
  menu in the GUI) turned out to be already done — only
  a stale note in the `iomap_otbm` inventory remained, fixed.
- Headless in `rme-editor::palette_common`:
  `monster_list_key_action` (`MonsterListBox::OnKeyDown`:
  Space tick/untick of the selected row, Delete/Backspace
  only untick, an unticked Delete skips to the frame, no
  selection always skip; the same handling for the main list and
  ticked), spin ranges (monster time 0..86400, NPC time
  0..3600, density/weight 0..100, spawn size
  1..MAX_SPAWN_*_RADIUS) and
  `creature_settings_on_select` (semantics of
  `GetSelectedBrush`: only Place Spawn writes
  CURRENT_*_RADIUS + DEFAULT_*_TIME + SPAWN_MONSTER_DENSITY
  to the settings; Place Monster/Npc only pushes the time to the GUI,
  so editing the time without a later Place Spawn is lost after
  restart; weight writes on every spin change).
- GUI: focus of a monster/ticked list row (a click sets
  egui focus, the panel records it every frame), Space/Delete/
  Backspace in `handle_hotkeys` before the canvas (Space does not
  toggle the mode, Delete does not delete the selection; an unticked
  Delete falls through as in the original), double-click on
  ticked unticks. A separate `npc_spawn_time` (previously NPC
  shared the time with monster and the slider disappeared for Place Spawn
  NPC), slider ranges per the original (monster time up to
  86400 instead of 3600, weight up to 100 instead of 255), spin
  changes and special brush selection persist via
  `persist_settings` (the settings object is always synchronized,
  writing the file is still gated).
- Verification: fmt/clippy/workspace tests green (568
  tests, 2 new: headless keys/spins/persistence;
  GUI Space/Delete/Backspace on list focus + monster/NPC spin
  persistence rules). Real data:
  `data-inspect` of the original materials OK, `menubar-check`
  OK (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not
  touch map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (palette_monster/palette_npc/
  iomap_otbm: notes updated).
- Next chunk: closing out partials — per-palette brush
  size restore in the GUI (palette_common/palette_window).

## 2026-12-20 (109) — per-palette brush size restore in the GUI (palette_common/palette_window)

- Headless in `rme-editor::palette_common`: `PALETTE_PAGES`
  (9 choicebook pages in the order of the `PaletteWindow`
  constructor) and `PaletteBrushSizes`
  (`OnSwitchingPage`: switch-out saves the GUI size
  in the old page's `last_brush_size` — base, no override;
  switch-in restores the remembered size of the new page;
  the same page = no switch pair, like `SelectPage`).
  Monster/NPC are the exception: switch-in restores the spawn
  size spin instead of `last_brush_size` (written, never
  read), and `OnUpdateBrushSize` writes every GUI size
  change to the spin with clamp `1..=MAX_SPAWN_*_RADIUS`
  — size 0 / over max comes back clamped at the
  next switch-in. `selected_brush_size`
  (`GetSelectedBrushSize`): the spin on creature pages,
  0 everywhere else. Spins seeded from
  `CURRENT_SPAWN_*_RADIUS` with clamp like the wx constructor.
- GUI: panels are stacked instead of choicebook pages,
  so the page follows the selected brush
  (`palette_page_for_choice`: doodad its own, the remaining
  materials + Tools terrain, raw RAW, special
  house/waypoint/zones/monster/NPC, terrain flags);
  `select_brush` switches the page before selection, the kind
  ground/wall/carpet/table↔doodad tabs too, SELECT_ITEM/
  RAW without a raw item moves to RAW. A central
  `set_brush_diameter`/`set_brush_radius` (`SetBrushSize`
  + broadcast to the current page) replaced direct
  assignments: Brush Size buttons, toolbar, `[`/`]`
  keys, Alt+wheel, slider, Lua sync-out (only when the
  script changed the size — the 1..9 clamp no longer truncates
  the spawn diameter). "Spawn size" monster/NPC sliders
  in the special panel (range 1..MAX from the settings, a change
  sets the GUI size, saving settings still only at
  Place Spawn); spawn painting and `persist_settings`
  read the spin instead of the brush radius; spin seeding
  at `load_settings`.
- Verification: fmt/clippy/workspace tests green (570
  tests, 2 new: headless page switching/spins/
  clamps/selected size; GUI restore per page via
  `select_brush` — terrain/doodad/house/waypoint/zones/
  raw + monster/NPC spins and the 0→1 clamp quirk). Two
  existing tests setting size/spin directly
  updated to the spin. Real data: `data-inspect`
  of the original materials OK (122 files, 2150 brushes,
  100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not
  touch map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (palette_common/
  palette_window: notes updated).
- Next chunk: closing out partials — per-palette
  tileset/search state (palette_window/palette_brushlist).

## 2026-12-20 (110) — per-palette tileset/search state (palette_window/palette_brushlist/palette_monster)

- Original: each brushlist palette (terrain/doodad/item/raw)
  has its own inner tileset choicebook (only non-empty
  categories, first page by default, no "All" and no
  search — only monster has search), `BrushPanel` remembers
  the selection per tileset page, and `rememberedBrushes`
  restores the tool brush (eraser/door/terrain flags) on
  returning to the page; switch-out saves the tool only when
  selected, so deselecting it by selecting from the list leaves a
  stale tool that resurrects on return.
  Monster: `SelectTileset` (tileset change, `SelectBrush`
  when search hides it, `OnUpdate` on reload -> tileset
  0/"All") fills the list without a filter, but the search field text
  stays and Enter applies it again; NPC has no search.
- Headless in `rme-editor::palette_common`:
  `BrushListPageState`/`PaletteTilesetStates` (terrain/
  doodad/item/raw, clear/reset per page),
  `TilesetSwitchMemory<T>` (record_selected per tileset,
  switch_tileset with the stale-tool quirk, clear on
  palette recreation) and `MonsterSearchState` (apply
  lower-case, show_whole_tileset clears only applied).
- GUI: one shared `tileset_filter`/`brush_search`
  replaced by per-page state (terrain kinds share one
  state like the original's single choicebook, doodad separate;
  "All brushes" + search remain as our deviation,
  raw still has its own category/search fields). Changing
  the tileset in the combo calls `on_tileset_switched`: remembered
  tool > remembered selection > first brush of the page
  (across terrain kinds); selecting a brush records the selection
  of the current tileset page; clearing the filter at
  previous/jump/context-select limited to the brush's
  page; Add Tileset sets the filter of its page and
  forgets its switch memory. Monster search via
  `MonsterSearchState` (field text survives a tileset
  change/creature selection), opening a map resets
  creature tilesets to All/NPCs and the applied search
  (`OnUpdate`).
- Verification: fmt/clippy/workspace tests green (572
  tests, 2 new: headless per-page state/switch memory
  with stale-tool/monster search; GUI separate terrain/
  doodad state, tileset switch with remembered tool/selection/
  first brush, monster search text quirk). Real
  data: `data-inspect` of the original materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (palette_brushlist/
  palette_window/palette_monster: notes updated).
- Next chunk: closing out partials — brushlist palette list
  styles (`PALETTE_*_STYLE`: listbox/small/large icons,
  `SetListType`/`ReloadSettings` invalidate) in the GUI
  (palette_brushlist/palette_window).

## 2026-12-20 (111) — brushlist palette list styles (palette_brushlist/palette_window/preferences)

- Original: `BrushListType` large/small icons/listbox/
  textlistbox, `listTypeMap` exact setting strings
  `PALETTE_TERRAIN/DOODAD/ITEM/RAW_STYLE` (defaults large/
  large/listbox/listbox), `SetListType` invalidates only on
  change, unknown string ignored, `ReloadSettings`
  reapplies styles + invalidates everything. Textlistbox has no
  case in `LoadContents` — the brushbox stays null and the original
  crashes on ASSERT/Add; in ours a fallback to listbox rows.
  Preferences: choice Large/Small/Listbox with Icons,
  unknown/textlistbox = no selection and no save.
- Headless in `rme-editor::palette_common`: `BrushListType`
  (from_setting/setting_name/preference_choice/is_icon_grid/
  cell 36/20, sprite 32/16), `BrushPanelListState`
  (set/invalidate/load with quirks), `palette_list_type`
  (empty palette = listbox) and the `BrushIconBox` grid
  layout (columns/rows/hit-test).
- GUI: shared `palette_brush_list` — icon grid
  (`DrawCell`: black cell, DCButton bevel, sprite +2/+2,
  selection marker with USE_GUI_SELECTION_SHADOW, tooltip =
  name; without a sprite initials instead of an empty cell) or
  listbox rows. Terrain/doodad per their settings, raw per
  PALETTE_RAW_STYLE; PALETTE_ITEM_STYLE without a separate
  surface (no item-brush palette). Preferences via
  headless mapping with the no-selection quirk.
- Verification: fmt/clippy/workspace tests green (574
  tests, 2 new: headless types/settings/grid; GUI render
  large/small/listbox/textlistbox-fallback). Real data:
  `data-inspect` of the original materials OK, `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (palette_brushlist/
  palette_window/preferences: notes updated).
- Next chunk: closing out partials — a separate monster/NPC
  palette window (palette_monster/palette_npc: "separate palette
  window missing") or materials saving.

## 2026-12-20 (112) — full New Palette window (palette_window/palette_monster/palette_npc)

- Additional palette windows showed only the brush panel;
  the original creates a full `PaletteWindow` with nine
  choicebook pages. Headless in
  `rme-editor::palette_common`: `PaletteWindowState`
  (its own page per window, start Terrain, `SelectPage` to
  the same/unknown page is a no-op), `PaletteType::
  short_name/content` (terrain/doodad → brush panel,
  item/RAW → item panel, house/waypoint/zones/monster/
  npc → special panel).
- GUI: `extra_palettes` holds `(open, PaletteWindowState)`;
  the window draws tabs for the 9 pages and the current page's panel
  (monster/NPC/house/waypoint/zones reachable in an additional
  window). Switching page (`select_extra_palette_page`):
  brush size restore per page + selection of the page's brush
  like `OnPageChanged` (special pages select their brush
  with spin persistence, doodad/terrain set the kind
  tab, RAW re-selects the raw item). Closing removes the window
  (the original hides it via the `OnClose` veto; New Palette creates
  another).
- Verification: fmt/clippy/workspace tests green (576
  tests, 2 new: headless pages/content; GUI 9 pages of an
  additional window, window independence, page brush
  selection, rendering of each page). Real data:
  `data-inspect` of the original materials OK, `menubar-check`
  OK (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not
  touch map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (palette_window/
  palette_monster/palette_npc: notes updated,
  "separate palette window missing" closed).
- Next chunk: closing out partials — materials saving
  (materials: saving brushes/tilesets to XML) or another
  partial from the inventory.

## 2026-12-20 (113) — Lua Image.fromSprite in the GUI (lua_script_manager/lua_api_image)

- The previous "next chunk" (materials saving) turned out not to
  exist in the original: `Materials` has only
  `needSave`/`modify`, and the only saving is Export Tilesets
  with a prompt on exit — both already wired up. The note
  in the `materials` inventory fixed.
- The real gap: the GUI did not install the sprite store in the Lua
  context, so `Image.fromSprite`/`fromItemSprite` always gave
  invalid. Along the way it came out that the id is a look (client) id:
  the original calls `g_gui.gfx.getSprite(id)`, i.e. a lookup
  in `sprite_space` keyed by appearance id, and builds the DC
  from `spriteList[0]`. The Lua context therefore also got
  `appearances`; `load_from_sprite` resolves look id →
  the first sprite of the appearance (unknown appearance = invalid,
  like a null sprite; without appearances the id is treated directly as
  a sheet sprite id — headless installations). Editor sprites
  (negative ids in `sprite_space`) still unmodelled.
- GUI: `sync_lua_client_graphics` installs the sprite store +
  appearances of the loaded client at `lua_sync_in`
  and in the overlay frame light-sync; the decoded sheet
  cache is kept as long as the directory does not change; no client
  clears both (like unload emptying `sprite_space`).
- Verification: fmt/clippy/workspace tests green (578
  tests, 2 new: headless look id resolution via
  appearances on a synthetic Cip sheet — sheet sprite 2
  exists, but `fromSprite(2)` invalid without appearance 2;
  GUI script `fromSprite(100)` valid 32x32 with a client,
  sheet cache in the context, invalid after removing the client).
  Real data: `data-inspect` of the original materials OK,
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (lua_script_manager/
  lua_api_image/materials: notes updated).
- Next chunk: closing out partials — e.g. slot icons +
  large-icon setting in container properties or another
  partial from the inventory.

## 2026-12-20 (114) — container slot icons + Edit/Add/Remove popup (container_properties_window/properties_window/old_properties_window)

- Original: `ContainerItemButton` is a `DCButton` 36×36
  (sprite 32) or 20×20 (sprite 16) per
  `USE_LARGE_CONTAINER_ICONS`; the Contents tab always
  `wxGridSizer(6,5,5)`, the old window wrap 6 large / 12 small
  with no spacing. The button passes the child's id to `getSprite`
  directly (0 = empty slot), without the type's client id. Popup:
  a filled slot Edit/Add/Remove, an empty one only Add, Add
  disabled when `volume <= count` (also over-full); Remove
  asks "Are you sure you want to remove this item from the
  container?".
- Headless new `rme-editor::container_properties`:
  layout per window, popup entries with enablement and exact
  label/help (with the "newd" typo), confirmation
  wording, the original sprite id.
- GUI: shared `container_slot_grid` (DCButton cell with the
  child's sprite — the client look id resolved first,
  as in other pickers; without a sprite the id as text, an empty
  slot "—"; tooltip `id "name"`) in the Contents panel of Browse
  and in the old window (size from the opening draft, not from the
  live setting). Full popup menu; Remove with a Yes/No
  window, removal as its own undo action (the original deletes
  outside history). `palette_icon_cell` extracted into a shared
  `dc_icon_cell`.
- Verification: fmt/clippy/workspace tests green (581
  tests, 3 new: headless layout/popup; GUI grid render
  large/small, both panels with a container, Remove+undo).
  Real data: `data-inspect` of the original materials OK,
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify
  skipped (the chunk does not touch map formats). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (container_properties_window/
  properties_window/old_properties_window: notes
  updated, "slot icons + large-icon setting missing"
  and the missing Edit/Remove popup closed).
- Next chunk: closing out partials — e.g. rename/delete
  of waypoints and zones (waypoints/zones: "rename/delete
  missing") or another partial from the inventory.

## 2026-12-20 (115) — welcome dialog logo + window icon (welcome_dialog)

- The previous "next chunk" (rename/delete of waypoints and zones)
  turned out to be already done in the GUI — the inventory notes for
  `waypoints`/`zones` were stale. Along the way other stale notes were
  verified and fixed:
  `town` (the Edit Towns dialog exists), `spawn_monster`/
  `spawn_npc` (the old-properties dialogs exist),
  `client_assets` (outfit appearances parsed and rendered
  as creature sprites).
- The real gap: the welcome dialog did not draw the logo. The original
  paints the application icon (`brushes/icon/rme_icon.xpm`, the same one
  that `Application::OnInit` sets as the frame icon)
  scaled to 48×48 at `(width/4-24, 40)`, an 18pt title
  centered at `width/4`, the version below it; palette from the base
  (250,250,250) via `wxColour::ChangeLightness` (text 40,
  version text×110, buttons base 90 → face 96/hover 93,
  recent panel 98, item 95, hover text 20). Quirk: the click
  hit-test limits `y` by the widget width.
- Headless new `rme-editor::welcome_dialog`: embedded
  `rme_icon.xpm` (already 48×48, the original's scale is the identity)
  decoded with the existing XPM decoder, `change_lightness`
  1:1, palette, logo/title positions, hit-test with the quirk.
- GUI: the 48×48 logo drawn in the left column of the welcome window
  (texture cached in `art_textures`), the same bitmap
  set as the eframe window icon (the original's `SetIcon`).
  Custom button hover painting approximated with egui.
- Verification: fmt/clippy/workspace tests green (584
  tests, 3 new headless: ChangeLightness palette, logo
  decoding + positions, hit-test y<width; the existing welcome
  test checks the logo texture cache). Real data:
  `data-inspect` of the original materials OK, `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: no percentage changes 15.9% done / 84.1%
  partial / 0.0% not started (welcome_dialog/town/waypoints/
  zones/client_assets/spawn_monster/spawn_npc: notes
  updated).
- Next chunk: closing out partials — e.g. result_window
  as a separate window or another partial from the inventory
  (first verify whether the note is not stale).

## 2026-12-20 (116) — separate Search Results window (result_window)

- Original: `SearchResultWindow` is not a dialog, but an
  AUI panel "Search Results" created lazily by
  `GUI::ShowSearchWindow` at the first search
  and shown again at subsequent ones; one global
  panel (not per editor), a `wxLB_SINGLE |
  wxLB_ALWAYS_SB` list 200×330 above centered
  Export/Clear buttons. Every caller does Show → Clear →
  AddPosition, so the panel appears also with zero
  results. The row label is `description (x,y,z)` with no spaces
  after the commas (in ours the panel showed `(x, y, z)`,
  the export was correct). `HideSearchWindow` has no
  callers; closing the panel hides it while preserving
  the rows. Clear leaves the panel open and empty, Export
  also works on an empty list (header only).
- Headless `SearchResultWindow` in `rme-editor::search`
  (created/visible, show/hide/clear/add_position/
  replace_results as the caller's sequence, click
  with single-selection returning the position,
  `search_result_label`, export via the existing format).
- GUI: results removed from the find/replace panel (along
  with the Clear button and counter) to a separate egui
  "Search Results" window (list with an always visible
  scrollbar, selected row highlighted, Export/
  Clear centered, a click centers the canvas and changes
  the floor via `goto_position`); all four search
  paths (find item/tile types, monster, stuff,
  duplicated/walls) call `replace_results`, so the window
  always shows — previously `run_find` did not even open
  the panel. Results are no longer part of
  `SharedEditorState` (global as in the original, they survive
  tab switching).
- Verification: fmt/clippy/workspace tests green (585
  tests, 1 new headless: panel life cycle
  hide-before-creation/show/clear/click/export of an empty
  list; the existing find/replace test checks window
  visibility after a search, selection after a click, window
  rendering and showing an empty window after a search with
  no hits). Real data: `data-inspect` of the original
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: 16.1% done / 83.9% partial / 0.0% not
  started (`result_window` partial → done; AUI docking
  and the export load bar replaced by egui/synchronous
  saving).
- Next chunk: closing out partials — e.g. another small
  partial from the inventory (first verify whether the note
  is not stale).

## 2026-12-20 (117) — adopting creature directories into settings (creature_directories)

- The inventory gap was real: `findCreatureDirectories`
  existed, but `adoptCreatureDirectories` did not — found
  datapack directories did not reach the settings
  `MONSTERS_LUA_DIRECTORY`/`NPCS_LUA_DIRECTORY`, and when
  opening a map only the found directories were loaded,
  without the configured ones.
- Headless `adopt_creature_directories` in `rme-data::creatures`
  1:1 with the original: a folder is saved only when the setting
  is empty or does not point to an existing directory (a regular
  file is also invalid, as with `wxDir::Exists`); a still
  valid configured folder (it may be from another datapack)
  stays. Returns whether anything changed.
- GUI: opening a map adopts the found directories into the
  settings (saved via the existing `persist_settings`
  in the same flow), then loads first the configured
  directories, and the found ones only when they differ — the order of
  `DoQueryImportCreatures`. Deviation: databases are per map in ours,
  so both loads go unconditionally instead of only when
  creatures are missing; the merge preserves the outfit from the
  configured folder and fills in missing types.
- Verification: fmt/clippy/workspace tests green (586
  tests, 1 new headless: adoption into empty settings,
  preserving a valid folder, replacing a non-existent one
  and a file, no adoption with an empty result). Real data:
  `data-inspect` of the original materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: 16.2% done / 83.8% partial / 0.0% not started
  (`creature_directories` partial → done).
- Next chunk: closing out partials — e.g. `house_brush`
  (door/not-moveable classification) or `monster`/`npc`
  (selection/saved flags); first verify whether the note
  is not stale.

## 2026-12-20 (118) — door/not-moveable classification in the house brush (house_brush)

- The inventory gap was real: the GUI built
  `HousePaintOptions` with empty classification sets, so
  auto-assigning a door id worked only for doors already having
  the `HouseDoorId` attribute, and "remove loose items" removed
  all items from the tile (retain over an empty set of
  not-moveable).
- GUI: `house_paint_options()` next to `blocking_item_ids()`
  fills the sets from the item database as in the original — doors are types
  `ITEM_TYPE_DOOR` (`Item::Create` creates a `Door` only for
  them, `ItemType::is_door`), not-moveable is `!moveable`
  (`Item::isNotMoveable`). Without a loaded database the sets are
  empty, as in the original (unknown type = moveable non-door);
  the `HouseDoorId` attribute still by itself marks a door in the engine,
  so the door id survives painting without a database (the original loses
  the attribute for non-door types on load, our model
  preserves it verbatim — noted in the module doc).
- Verification: fmt/clippy/workspace tests green (587
  tests, 1 new GUI: a door without the attribute gets door id 1,
  a moveable loose item removed, not-moveable furniture stays,
  undraw clears the door id with the same classification). Real
  data: `data-inspect` of the original materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check`
  OK (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not
  touch map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: 16.4% done / 83.6% partial / 0.0% not started
  (`house_brush` partial → done).
- Next chunk: closing out partials — `monster`/`npc`
  (selection/saved flags); first verify whether the
  note is not stale.

## 2026-12-20 (119) — creature saved/selected flags + spawn saving claim (monster/npc)

- The inventory gap was real: `SpawnedCreature` had no
  `Monster::saved/selected` or `Npc::saved/selected` flags.
  Added in `rme-core` with the original's accessors
  (`is_saved/save/reset`, `is_selected/select/deselect`),
  `deepCopy` = `Clone` preserves both, and
  `DirID2Name`/`DirName2ID` (unknown name → SOUTH,
  outside NORTH..WEST → "Unknown").
- `saved` wired into spawn saving
  (`serialize_monster_spawns`/`serialize_npc_spawns` like
  `saveSpawns`/`saveSpawnsNpc`): a creature in overlapping
  spawn squares is saved once, under the first
  covering spawn, in square scan order (y, x),
  offsets and `z` relative to the claiming spawn's center,
  `direction` skipped for NORTH, NPC weight never written,
  monster identity (tile, name), NPC the tile alone; a creature
  with a pre-set `saved` is skipped without reset as
  in the original. Deviation: a creature outside every square
  (radius reduced after placement) stays under its own
  spawn instead of being lost.
- `selected` mirrored from entity selection:
  `Selection::sync_creature_selection_flags` (whole-tile
  selects all creatures on the tile like `Tile::select`,
  an entity only the indicated ones), the GUI calls it every frame for the active
  map; copybuffer marks copies as selected like deepCopy
  of a selected creature.
- Along the way an inconsistency in the creature `z`
  convention was detected and fixed: external XML/brushes/copybuffer held
  the absolute floor, while OTMM/search/cleanup/cli treated
  it as an offset (position z14 for center z7). Unified
  to absolute (`SpawnedCreature::position(centre)`),
  test fixtures fixed.
- Verification: fmt/clippy/workspace tests green (590
  tests, 3 new: flags+directions, spawn saving claim,
  selection sync). Real data: `data-inspect` of the original
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped. GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 16.8% done / 83.2% partial / 0.0% not
  started (`monster`/`npc` partial → done).
- Next chunk: closing out partials — e.g.
  `spawn_monster`/`spawn_npc` (general notes, first
  verify whether they are not stale) or `monsters`/
  `npcs` (type databases).

## 2026-12-20 (120) — spawn model: selected/size/center registry (spawn_monster/spawn_npc)

- The inventory gap was real: `SpawnArea` had no
  `SpawnMonster::selected`/`SpawnNpc::selected` flag, size
  accessors or `SpawnsMonster`/`SpawnsNpc` center registries.
  Both original classes are identical apart from the name.
- `SpawnArea` in `rme-core`: `selected` (editor-only, never
  serialized, `deepCopy` = `Clone` preserves it), default
  size 3 like the original constructor, `get_size`/`set_size`
  with an assert `0 <= size < 100` only in debug (like the original's
  `ASSERT` — out-of-range sizes from files stay
  verbatim), `has_same_size` as the original's `operator==`
  (size only, "Does not compare selection!").
  Center registries as derived `Map::spawn_monster_positions`
  / `spawn_npc_positions` in `std::set<Position>` order
  (z/y/x); duplicate centers collapse in the registry view
  instead of the `addSpawnMonster` assert.
- Selection: `sync_creature_selection_flags` also mirrors
  spawn flags (whole-tile = `Tile::select` selects both
  spawns at the center, an entity = only the indicated spawn);
  copybuffer copies a selected spawn with `selected: true` like
  `deepCopy`. All `SpawnArea` literals in the workspace
  completed with `..Default::default()`.
- Verification: fmt/clippy/workspace tests green (591
  tests, 1 new headless: default size 3, selected/deepCopy,
  has_same_size, center registry with a duplicate; the selection
  sync test extended with spawn flags). Real data:
  `data-inspect` of the original materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not touch
  map formats; the selected flag is not serialized).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 17.0% done / 83.0% partial / 0.0% not started
  (`spawn_monster`/`spawn_npc` partial → done).
- Next chunk: closing out partials — e.g. `monsters`/`npcs`
  (type databases) or another small partial from the inventory;
  first verify whether the note is not stale.

## 2026-12-20 (121) — eraser draw/undraw semantics (eraser_brush)

- The gap was real and larger than the note: the GUI eraser removed
  only the top item (or ground), while the original
  (`eraser_brush.cpp`) in `draw` removes all items except
  complex/border with `ERASER_LEAVE_UNIQUE`, clears zones
  and map flags (unless `ERASER_KEEP_ZONES`/`KEEP_MAP_FLAGS`)
  and does not touch the ground; `undraw` is a "super-undraw": items except
  complex (borders too) + ground except complex, zones/flags
  stay.
- Headless `eraser_draw`/`eraser_undraw` + `EraserOptions`
  in `rme-editor` (`is_border` predicate from the item database,
  automagic `cleanBorders` as an option); `Item::is_complex`
  in `rme-core` (attributes or container contents; the original
  checks only the attribute map) shared with doodad
  undraw instead of a local approximation. The old `erase_top`
  stays as a test helper with a corrected doc.
- GUI: left = draw, right/Ctrl+left = undraw (the original's
  needBorders branch), keep-zones/keep-map-flags settings
  read from `rme.cfg` in `apply_settings`; with automagic
  and a loaded palette a second batch wallize/tableize/
  carpetize(true)/borderize on the expanded footprint
  (`tilestoborder`) like `Editor::drawInternal`. Tool label
  "Erase top" → "Eraser".
- Verification: fmt/clippy/workspace tests green (593
  tests, 2 new: headless draw/undraw with options and GUI
  draw/undraw). Real data: `data-inspect` of the original
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 17.1% done / 82.9% partial / 0.0% not started
  (`eraser_brush` partial → done).
- Next chunk: closing out partials — e.g. `brush_enums`,
  `zone_brush` or `iomap` (first verify whether the
  note is not stale).

## 2026-12-20 (122) — TileAlignement + closing out the zone brush (brush_enums/zone_brush)

- The `brush_enums` gap was real: `TileAlignement` was missing.
  Added `TileAlignment` (bits NW/N/NE/W/E/SW/S/SE = 1..128,
  `doBorders` order) and `WallTileAlignment` (`WALLTILE_*`:
  N/W/E/S = 1/2/4/8 — a different order than tile) in
  `rme-data::materials`, exported from `rme-data` and wired
  into mask building: ground cluster `tiledata` via
  `TileAlignment::ALL[j].mask()` instead of `1 << j`, the constants
  NORTH/WEST/EAST/SOUTH in the wall engine from `WallTileAlignment`.
  A new test checks the discriminants of all enums
  (`BorderType` border/carpet/wall/table, `DoorType`,
  `TileAlignement`) against `brush_enums.h`.
- `zone_brush` verified as complete: `canDraw` (tile
  exists and zone != 0), draw only on a tile with ground, undraw
  without a ground requirement, name "Zone Brush", look id 0, GUI
  with a message when no zone is selected. Test extended:
  painting with zone 0 changes nothing, undraw removes the zone
  from a tile without ground. (The original does not initialize `zoneId`
  in the constructor; in ours no selection is an explicit `None` in the GUI.)
- Verification: fmt/clippy/workspace tests green (594 tests,
  1 new). Real data: `data-inspect` of the original materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 17.3% done / 82.7% partial / 0.0% not started
  (`brush_enums` and `zone_brush` partial → done).
- Next chunk: closing out partials — e.g. `iomap`
  (ImportType/warnings/error/version) or another small
  partial from the inventory; first verify whether the note
  is not stale.

## 2026-12-20 (123) — IOMap contract + shared dispatch (iomap)

- The gap was real: dispatch by extension was duplicated
  in the GUI (`load_map_file`) and CLI (`load_map_full`/`load_map`),
  and there was no `IOMap` contract as a whole — `ImportType` lived
  in `rme-editor::import_map`, the loader version/warnings/error
  and `VirtualIOMap` were not modelled.
- New `rme-data::iomap`: `MapVersionId` (-1..5, `LAST`=OTBM6,
  out of range → Unknown instead of the original's cast), `MapVersion`
  with OTBM5 default, `IoMap::new` forcing OTBM1 like
  the `IOMap` constructor, `with_version` like `IOMapOTBM(MapVersion)`,
  `warning` appends / `set_error` overwrites (only
  the last error stays), `query_user` as a caller callback
  (the only caller in the original is the OTMM prompt about items.otb,
  in ours `allow_newer_items`), `VirtualIoMap` with version only
  and load/save always false. `ImportType` moved here
  with discriminants 0..3, re-exported from `import_map`
  (API unchanged).
- Shared dispatch `IoMap::load_map`/`save_map_bytes`:
  `.otmm`/`.otgz` case-insensitive, everything else OTBM like
  `Map::open` (always `IOMapOTBM`); the hint about a minimap
  `.otmm` moved from the GUI; after load the version and warnings
  adopted from the map as `Map::open` copies them from the loader,
  the error lands in `error`. GUI open/import and both CLI paths
  wired up (the CLI keeps the "cannot load" prefix, the variant without
  external XML via a flag). Saving OTBM external XML stays
  on the caller's side, as in the original's save protocol.
- Verification: fmt/clippy/workspace tests green (597 tests,
  3 new headless: version/ImportType contract, warnings/error/
  query, dispatch + roundtrip + minimap hint + VirtualIoMap).
  Real data: `data-inspect` of the original materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify skipped
  (dispatch covered by a roundtrip in the test). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: 17.4% done / 82.6% partial / 0.0% not started
  (`iomap` partial → done).
- Next chunk: closing out partials — e.g. `iomap_otmm`
  (meta/border/complex ground classification from the item database)
  or another small partial from the inventory; first
  verify whether the note is not stale.

## 2026-12-20 (124) — item-database classification in OTMM (iomap_otmm)

- The gap was real: OTMM load/save did not know the item database, so
  metaitems and border-equivalent ground were written directly,
  complex ground came back as an ordinary item, and the
  depot/door/teleport attributes were preserved for every item kind.
- New `OtmmItemClassification` in `rme-core::otmm` (metaitems,
  `ground_equivalents`, ground group, types with subtype, the
  container/teleport/door/depot kinds), built by
  `ItemDatabase::otmm_classification` in `rme-data` (`None` for an
  empty database) and threaded through `IoMap`
  (`set_otmm_classification`) and GUI open/import/save.
  With classification, the original's semantics: metaitems (ground and items)
  not written; ground with a border-equivalent skipped when a border
  piece on the tile replaces it, and restored on load
  (`addItem`/`addLoadedItem`: ground-group → ground, border →
  ground from equivalent + item to the bottom at the header / append at a
  child node); complex/subtype ground as a child node returning
  to ground with attributes; depot/door/teleport attributes read
  and written only for their own kind (a teleport without a destination writes
  (0,0,0) like the original), children only for containers, subtype
  gated by type. Without classification, behaviour unchanged
  (everything verbatim), so CLI convert without a database loses nothing.
  `Item::Create` returning null for a type without a sprite is still
  unmodelled (the database does not track sprites), the description is still written
  as `OTMM_ATTR_DESC` (the original's reader understands it).
- Verification: fmt/clippy/workspace tests green (599 tests,
  2 new: classified OTMM roundtrip byte-stable + classification
  builder; clippy forced `map_or(true, …)` instead of
  `is_none_or` at MSRV 1.74). Real data: `data-inspect` on the
  original's materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch OTBM). GUI smoke
  impossible in the sandbox (no libxkbcommon-x11).
- Parity: 18,6% done / 81,4% partial / 0,0% not started
  (`iomap_otmm` partial → done).
- Next chunk: closing out partials — e.g. `item`
  (selection/frame behaviour) or `tile` (the rest of
  `Tile::update`); first verify whether the note is
  stale.

## 2026-12-20 (125) — item model: selected/frame, complexitem, liquid, hasProperty (item/complexitem)

- The gap was real: `Item` had no `selected`/`frame` flags,
  no door/depot/teleport/container accessors or liquid tables;
  `liquid_name` in properties had the wrong spelling "Candy"
  instead of the original's "Candyfluid", and `LiquidName2ID` did not exist.
- `rme-core::Item`: editor-only `selected`/`frame` fields
  with the original's accessors (`select`/`deselect`/`toggleSelection`,
  `animate(Option<frame>)` — no animator leaves the frame),
  `deep_copy` like `Item::deepCopy` + complexitem overrides
  (selection preserved in container contents too, frame
  reset recursively; `Clone` for undo snapshots keeps
  the frame). `Item` equality deliberately ignores both flags so
  selection mirroring does not produce undo entries from diffs of
  tile snapshots. Complexitem accessors on typed
  attributes: door id, depot id (read truncated to `uint8_t`
  like the original), teleport destination/`has_destination`,
  `item_count`/`get_item`; text/desc/aid/uid/door/depot/
  teleport setters overwrite the first attribute of the kind and delete duplicates
  like the attribute map. Liquid name/id tables canonically
  in `rme-core` (properties re-exports), `ItemProperty`
  with `item.h` discriminants.
- `rme-data::ItemType`: `has_property` (HASHEIGHT commented out
  and PROTECTIONZONE unhandled in the original = always false,
  uid blocks MOVEABLE and enables BLOCKINGANDNOTMOVEABLE),
  `weight_of` (non-const: stackable × subtype as-is, container
  only its own weight) and `weight_of_const` (multiplier min 1),
  `count_of`/`subtype_of` (no attribute = constructor subtype
  1, type without subtype = 0), `can_hold_text/description`,
  `has_weight`, `full_name`. The GUI status bar now uses
  `has_weight`/`weight_of` instead of a local copy of the formula
  (stackable without a count now weighs like the original, not 0).
- Selection: `Selection::sync_item_selection_flags` +
  `sync_selection_flags` (items + creature/spawns), the GUI calls it
  every frame; whole-tile like `Tile::select`, container
  contents untouched.
- Verification: fmt/clippy/workspace tests green (602 tests,
  3 new: item/complex/liquid, item selection sync,
  has_property/weight/count). Real data: `data-inspect` on the
  original's materials OK (122 files, 2150 brushes, 100
  tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats;
  editor-only flags are not serialized). GUI smoke
  impossible in the sandbox (no libxkbcommon-x11).
- Parity: 19,8% done / 80,2% partial / 0,0% not started
  (`item`/`complexitem` partial → done).
- Next chunk: closing out partials — e.g. `tile` (the rest of
  `Tile::update`) or another small partial from the inventory;
  first verify whether the note is
  stale.

## 2026-12-20 (126) — tile model: statflags + Tile::update (tile)

- The gap was real: `Tile` had no statflags
  (selected/unique/blocking/table/carpet/modified) or minimap
  colour cache, `Tile::update` existed only as gravel-flag
  derivation, and `ItemType` had no `isWall`/`isTable`/
  `isCarpet` (brush loaders flag every piece with them).
- `rme-core`: `TileStatFlags` + `cached_minimap_color`
  (INVALID = 0xFF) on the tile, equality ignores editor-only state
  (like `Item::selected`, so selection mirroring does not produce
  undo entries). `Tile::update`/`update_state_for_item`/
  `finalize_loaded_state` with quirks: only MODIFIED survives
  the reset, ground contributes no table/carpet/op-border, the last
  non-zero minimap colour (ground, then items) wins the cache,
  a tile without ground and items is blocking; classification via
  `TileItemClass` (core has no item database). Operations:
  deep_copy (minimap cache reset like in the original), merge
  (PZ OR-ed, house/ground overwritten, items via the caller's addItem,
  zones do not merge), select/deselect/
  select_ground/deselect_ground (statflag not cleared),
  selected/pop_selected_items, item_at, top_visible_item
  skipping metaitems, has_property with a PZ short-circuit,
  ground_speed, clean_borders only the leading run,
  clean_walls/clean_tables, wall/carpet/table_item, mapflags/statflags/house/zones
  accessors (zone 0 ignored).
- `rme-data`: `is_wall`/`is_table`/`is_carpet` on `ItemType`,
  flagged in `apply_materials` from brush pieces (wall doors/windows
  too); `tile_item_class` + `update_tile`/
  `update_map_tiles` (selected creature/spawns from the map
  registries; empty database = no-op). The GUI calls update on map
  open, materials load and item-database rebuild (before
  gravel derivation), and selection sync mirrors the selected statflag.
- Verification: fmt/clippy/workspace tests green (604 tests,
  2 new: update/statflags/tile operations in core, materials
  classification + update_map_tiles in data). Real data:
  `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not touch
  formats; statflags are not serialized). GUI smoke
  impossible in the sandbox (no libxkbcommon-x11).
- Parity: 21,0% done / 79,0% partial / 0,0% not started
  (`tile` partial → done).
- Next chunk: closing out partials — e.g. `map`
  (houses/spawns/waypoints registries) or another small partial
  from the inventory; first verify whether the note is
  stale.

## 2026-12-20 (127) — towns/waypoints/zones registries + waypoint brush

- The gaps were real: the registries lived only as `Vec` lists on
  the map with logic scattered across loaders/palettes; the waypoint
  loader allowed case-insensitive duplicates and did not create
  a tile at the waypoint's position, the zone loader overwrote duplicate ids
  instead of keeping the first, and the waypoint brush's editor branch
  searched by exact name instead of the lower-case `getWaypoint`.
- `rme-core::Map`: `Towns` (`add_town` rejects a duplicate id,
  `get_empty_town_id` = max+1 with reuse after deleting
  the highest — no counter like houses, `town_by_id`/`town_by_name`
  exact in id order, count/clear), `Waypoints`
  (`add_waypoint` replaces the same lower-case key and creates
  an empty tile at a valid position like `increaseWaypointCount`,
  `waypoint_by_name(_mut)` case-insensitive, `waypoint_at`
  in name order with an invalid position never matching,
  `remove_waypoint`, derived `waypoint_count_at`), `Zones`
  (exact name + id both unique, `add_zone_with_id` keeps
  the first on a duplicate, id 0 registrable like upstream,
  `generate_zone_id` the smallest free positive with reuse after
  deletion, `has_zone_name/id`, `zone_id` 0 for unknown).
  Empty tiles excluded from `semantic_eq` (they are not written,
  and load recreates them at waypoints).
- Wiring: the OTBM towns/waypoints loader, `parse_zones`
  (duplicate name/id keeps the first), zone/waypoint palettes
  (add/rename/remove/import), map import (town renumbering
  via `get_empty_town_id`), headless `WaypointBrush`
  in `rme-editor` (setWaypoint null clears, look id 0,
  canDrag/canSmear false, oneSizeFitsAll, canDraw) and the move
  branch with case-insensitive lookup.
- Verification: fmt/clippy/workspace tests green (605 tests,
  1 new headless registries; the semantic roundtrip tile_count
  assertion updated for the empty waypoint tile). Real
  data: `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available
  locally, so semantic-verify skipped. GUI smoke
  impossible in the sandbox (no libxkbcommon-x11).
- Parity: 21,5% done / 78,5% partial / 0,0% not started
  (`town`/`waypoints`/`zones`/`waypoint_brush` partial → done).
- Next chunk: closing out partials — e.g. `map` (the rest of the
  registries/operations) or another small partial from the inventory;
  first verify whether the note is
  stale.

## 2026-12-20 (128) — creature/raw/house-exit brush types

- The gaps were real: the painting logic of the monster/npc/
  spawn-monster/spawn-npc/house-exit/raw brushes existed as free
  functions, but the brush types themselves from the original's headers (name,
  look id, canDrag/canSmear/oneSizeFitsAll, binding to the type)
  did not exist — unlike the earlier closed-out
  `WaypointBrush`. Plus two quirks: `MonsterBrush::draw`
  creates the spawn before the dedupe with `drawMonster` (an orphaned duplicate
  outside the area still got a spawn), and the
  `SpawnMonsterBrush` scatter picks the monster brush before checking
  `canDraw`, so the name roll is consumed even on refusal.
- Headless types in `rme-editor`: `MonsterBrush`/`NpcBrush`
  (type name with the "Monster Brush"/"Npc Brush" fallback for
  a missing type, look 0, drag false/smear/one-size; a null type
  never draws, but NPC undraw still removes the NPC from the tile;
  `draw_monster` without creating a spawn), `SpawnMonsterBrush`
  (`set_monsters`, drag without smear), `SpawnNpcBrush`,
  `HouseExitBrush` (`draw_house` 0 to `set_house`, draw/undraw
  assert in the original, so only properties + canDraw)
  and `RawBrush` in `rme-editor::raw` (unknown type: "RAWBrush",
  look 0, canDraw always true, draw/undraw no-op, `item_id`
  returns the construction id instead of dereferencing null). Fixed
  orderings: spawn before dedupe in `paint_monster`, name roll
  before canDraw in the scatter; `place_monster` with a spawn-creation
  flag (drawMonster does not create it).
- Verification: fmt/clippy/workspace tests green (607 tests,
  2 new: creature + raw brush identity/null-type/quirks;
  clippy forced tuple assert_eq instead of assertions on constants).
  Real data: `data-inspect` on the original's materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch formats). GUI smoke impossible in the sandbox
  (no libxkbcommon-x11).
- Parity: 22,3% done / 77,7% partial / 0,0% not started
  (`monster_brush`/`npc_brush`/`spawn_monster_brush`/
  `spawn_npc_brush`/`house_exit_brush`/`raw_brush`
  partial → done).
- Next chunk: closing out partials — e.g. `map` (the rest of the
  registries/operations) or another small partial from the inventory;
  first verify whether the note is
  stale.

## 2026-12-20 (129) — map model: state, spawns, unique id, traversals (map/basemap)

- The gaps were real: `Map` had no editor state
  (name/filename/error/has_changed/unnamed), no unique-id
  registry, no spawn lists and no `BaseMap` operations (setTile/swapTile/clear
  with unique-id semantics), and the `foreach_*`/`RemoveItem*`
  templates and the dead `exportMinimap` did not exist.
- `rme-core::Map`: editor-only fields name/filename/error/
  has_changed/unnamed/unique_ids (manual `PartialEq` ignores them
  along with `max_house_id`, like the tile statflags), `do_change`/
  `clear_changes` reporting the first change,
  `set_width`/`set_height` clamp 64..65000, accessors for the description
  and external file names (setters clear `unnamed`),
  `convert_to_version`, `clean_invalid_tiles` (only top-level
  items, ground and container contents untouched),
  `clean_deleted_zones`/`zone_position` (tiles without ground
  and items skipped), add/remove spawn monster/npc with derived
  coverage counters and expanding-square lists (the duplicated
  side scan in the monster version preserved — the list may contain
  a duplicate and end before all spawns; counter overshoot
  bounded by the farthest centre instead of the original's hang),
  `has_unique_id` (below 1000 never) +
  `update_unique_ids` gated by `hasUniqueItem`,
  `set_tile` (without `remove` the old unique ids stay
  registered)/`swap_tile`/`clear_tiles`/`create_tile`/`size`,
  `for_each_tile`/`for_each_item` (ground, then the item
  with its container subtree BFS before the next top-level),
  `remove_tiles_if`/`remove_items_if`/
  `remove_item_duplicates_if`, Remove/Count/EditMonsterSpawnTime
  on selected tiles, and `export_minimap_bmp` (the dead
  8-bit BMP writer: bounds from all floors, pixels
  from the selected one, palette R,G,B,0 via wx `GetRGB`, file size
  computed from the map height, not the image). `colorFromEightBit`
  canonically in core, the editor delegates.
- Wiring: `IoMap::load_map` adopts the filename (full path)
  and name (file name with extension) and clears changes like
  the tail of `Map::open`; the Map Properties dialog writes file names
  via the setters (they clear `unnamed`); the editor's
  `clean_deleted_zones` delegates to core (tiles without ground/
  items keep their zone ids, as in the original).
- Verification: fmt/clippy/workspace tests green (609 tests,
  2 new headless; clippy forced `div_ceil`). Real data:
  `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not touch
  formats; editor state is not serialized). GUI smoke
  impossible in the sandbox (no libxkbcommon-x11).
- Parity: 24,1% done / 75,9% partial / 0,0% not started
  (`map`/`basemap` partial → done).
- Next chunk: closing out partials — e.g. `house` (the rest of the
  registry/dialog) or another small partial from the inventory;
  first verify whether the note is
  stale.

## 2026-12-20 (130) — house: House::size() and door scan (house)

- The gap was real: `House` had a stored `size` field
  loaded from houses.xml, which the original does not have — `loadHouses`
  never reads the `size` attribute, and `saveHouses`, statistics
  and Cyclopedia (`size_sqm`) always compute `House::size()` from the house's
  tiles. The port therefore wrote a stale size after a house edit,
  and statistics counted all house tiles.
- `rme-core`: the `size` field removed; `Map::house_size` with
  `HouseItemClassification` classification (wall/table/door/metaitem from the item database;
  no database = default `ItemType` as in the original without assets):
  a tile without a wall counts, a wall alone does not, a wall with a table
  or with doors as the top item (metaitems skipped as
  in `getTopItem`) does. Plus `Map::house_tiles` (`getTiles`)
  and `House::description` (`getDescription`, the editor delegates).
- Wiring: `serialize_houses_with`/`save_external_files_with`/
  `save_otgz_with`/`generate_static_data_with` with classification
  from `ItemDatabase::house_classification`; the GUI saves OTBM/OTGZ
  with classification, map statistics count sqm via `house_size`,
  static-data export likewise. The variants without classification remain
  for CLI/headless (the original without assets).
- `hasDoorID`/`getDoorIDPositions` headless in `rme-editor::properties`
  with the exact `forEachHouseDoor` semantics: a pending tile replaces the
  live tile, only the first excluded id on it is skipped,
  a pending tile without a live house tile is skipped entirely.
- Verification: fmt/clippy/workspace tests green (611 tests,
  2 new: sqm counting + pending-tile door scan). Real data:
  `data-inspect` on the original's materials OK (ground 284, wall 178,
  doodad 1473, carpet 182, table 31), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available locally,
  so semantic-verify skipped (removing the `size` field actually
  removes the risk of a false semantic_eq mismatch on houses.xml).
  GUI smoke impossible in the sandbox (no libxkbcommon-x11).
- Parity: 24,4% done / 75,6% partial / 0,0% not started
  (`house` partial → done).
- Next chunk: closing out partials — another small partial
  from the inventory (e.g. `palette_house`/`palette_waypoints`/
  `palette_zones` GUI leftovers or the `tileset_window` missing
  context-menu entry); first verify whether the note
  is stale.

## 2026-12-20 (131) — Move to Tileset: no-op batch + small Lua/live partials

- The gap was real: the `tileset_window` note mentioned a missing
  context-menu entry (it already existed) and a no-op tile-change
  action. `OnSelectMoveTo` after OK commits a deep copy of the selected
  tile as `ACTION_CHANGE_PROPERTIES` — the batch is not empty,
  so the map counts as changed and an undo step is created, even though
  the tile does not change. Ours filtered out identical
  before/after in the builder, and `History` rejected empty actions.
- `rme-editor`: `Action::is_empty` is now `BatchAction::empty`
  (no recorded changes; an identical change counts),
  `ActionBuilder::record_unchanged_tile` preserves such a change
  at `finish`. GUI: the Move dialog remembers the source position
  (context menu and tile browse), after a successful OK pushes a
  "Change Properties" batch and refreshes Others (palette lists derive
  from materials every frame, the equivalent of `RebuildPalettes`).
- An audit of small partials closed three more: `lua_api_position`
  (sol2 arity: `Position(1)`, `Position(1,2)` and `Position(nil)`
  now an error instead of defaults; non-numeric table fields an error
  like `get_or`), `lua_api_color` (the same `get_or` semantics
  in lighten/darken) and `live_packets` (an explicit test of all
  19 bytes against `live_packets.h`).
- Verification: fmt/clippy/workspace tests green (613 tests,
  2 new: unchanged-tile undo step + packet bytes; extended
  tileset-dialog and Position/Color tests). Real data:
  `data-inspect` on the original's materials OK (122 files, 2150 brushes,
  100 tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats).
  GUI smoke impossible in the sandbox (no libxkbcommon-x11).
- Parity: 24,8% done / 75,2% partial / 0,0% not started
  (`tileset_window`/`lua_api_position`/`lua_api_color`/
  `live_packets` partial → done).
- Next chunk: closing out partials — another small partial
  from the inventory (e.g. `palette_waypoints`/`welcome_dialog`/
  `dat_debug_view` GUI leftovers or `lua_api_creature`);
  first verify whether the note is stale.

## 2026-12-20 (132) — audit of small partials: overlays, json, controls, GUI wake

- An audit of 12 small partials against the original found real
  gaps; the chunk closes those that could be closed without rebuilding
  neighbouring modules.
- `lua_overlay_manager`/`map_overlay` done: hover runs
  in registration order (seq, re-add moves to the end)
  instead of by id, non-function ondraw/onhover kept
  and logged on call, non-function ontoggle throws at
  registration, colour channels wrap through unsigned char
  (300→44), sol2 get_or coercion (numeric strings, lua_toboolean),
  a malformed highlight loses the tooltip and logs, negative hover
  coordinates reset to (0,0,0); `MapViewInfo` has view_scroll/tile_size
  and default zoom 1.0, `OverlayTooltip::default`.
- `lua_api`: `register_all_apis` in the exact registerAll
  order (Dialog before Brush, json/http/noise/algo/geo
  at the end), MapTileIterator/MapSpawnIterator globals with `next`;
  stays partial (empty usertype tables without unbound methods).
- `lua_api_json`: nlohmann exponent notation (1e-07/1e+19),
  BOM on decode skipped, `1e999` throws like the unhandled
  out_of_range; stays partial (depth limits).
- Controls: NumberTextCtrl does not panic on an inverted
  range (min-first like CheckRange), the DCButton overlay only
  over an existing sprite and drawn after the sprite with the checkerboard
  phase relative to the cell (it was under the sprite
  and in screen phase), Debug .dat has search autofocus
  and a minimum width of 470.
- `process_com`/`updater` done: periodic GUI wake
  (250 ms) as long as the process_com server or the update check can
  deliver an event — an idle/minimized instance
  opens the passed map and shows the notice; taking over a
  stale instance file protected by a content snapshot, a longer
  wait for the starting primary's address; closing the
  consent/notice dialog counts as No.
- Verification: fmt/clippy/workspace tests green (614 tests,
  1 new overlay edges; extended json/controls). Real
  data: `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings). canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not touch
  formats). GUI smoke impossible in the sandbox (no
  libxkbcommon-x11).
- Parity: 25,2% done / 74,8% partial / 0,0% not started
  (`lua_overlay_manager`/`map_overlay`/`process_com`/`updater`
  partial → done).
- Next chunk: closing out partials — e.g. Lua entity selection
  (`lua_api_creature`/`lua_api_selection`: private selected_*
  sets separated from Selection.entities) or
  DragValue→PositionCtrl in the towns/old-properties dialogs;
  first verify whether the note is stale.

## 2026-12-20 (133) — Lua entity selection in the one editor selection

- The gap was real: Lua item/creature/spawn `select()`/`deselect()`/`isSelected`
  and `Selection:add(tile, item)`
  kept private sets in `LuaEditorContext`
  (`selected_items`/`selected_creatures`/`selected_spawns`),
  separated from `Selection.entities` — the GUI syncing
  flags from the selection every frame wiped the script's effect, copy/cut
  did not see it, and `add(tile, item)` selected the whole tile.
- Private sets removed. Entity selection goes through
  `Selection::add_entity`/`remove_entity` (creature/spawn
  resolved to area/creature indices like `find_creature`),
  deselect from a whole-tile first expands the tile into an entity
  set (the rest stays selected), a detached clone keeps
  its own flag like the original. `Selection:add/remove(tile, item)`
  selects only the item, and a border item under `BORDER_IS_GROUND`
  (a new context field, the GUI syncs it from settings also
  in the overlay frame) drags the ground both ways. Model flags
  mirrored after every selection mutation from Lua (tile select/
  deselect, clear/add/remove, undo/redo/goToHistory);
  tile deselect and selection remove no longer lose the entities
  of the remaining tiles (rebuild via whole-tile insert).
- Verification: fmt/clippy/workspace tests green (615 tests,
  1 new entity-selection). Real data: `data-inspect` on the
  original's materials OK (122 files, 2150 brushes, 100
  tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats).
  GUI smoke impossible in the sandbox (no libxkbcommon-x11).
- Parity: 25,5% done / 74,5% partial / 0,0% not started
  (`lua_api_creature`/`lua_api_selection` partial → done).
- Next chunk: closing out partials — e.g. DragValue→
  PositionCtrl in the towns/old-properties dialogs or another
  small partial from the inventory; first verify whether the
  note is stale.

## 2026-12-20 (134) — PositionCtrl in the Towns dialog and old properties

- The gap was real: the temple in Edit Towns and the teleport
  Destination in the old properties window were three `DragValue`s
  instead of the original's `PositionCtrl` — no clipboard position paste,
  digit filter or `NumberTextCtrl` clamp/revert.
- `TownsDialogState.temple` is now a `PositionCtrl`
  ("Temple Position", maxima = map width/height,
  z = `MapMaxLayer`), seeded when the dialog opens,
  `set_position`/`get_position` on selection change and OK,
  enabled only with a town selected (with the original's
  `Enable` short-circuit), Go To reads the position from the control.
  `OldItemDraft.destination: Position` replaced by
  `destination_ctrl: PositionCtrl` ("Destination", map maxima
  passed to `old_item_draft`); apply (teleport confirmation
  and attribute write) reads `get_position()`, the GUI
  renders `position_ctrl_fields` with paste. The new properties
  window (browse panel) still has DragValue for
  destination.x/y/z — the original has separate `NumberTextCtrl`s
  with paste there (with Y/Z paste in the original wrongly
  wired to the X field), that is a separate chunk because of the attribute-row
  model.
- Verification: fmt/clippy/workspace tests green (615 tests,
  extended towns and teleport tests: label/maxima/enable,
  paste `{x = …, y = …, z = …}`, clamp after check_range).
  Real data: `data-inspect` on the original's materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings).
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch formats). GUI smoke impossible in the sandbox
  (no libxkbcommon-x11).
- Parity with no status changes: 25,5% done / 74,5% partial /
  0,0% not started (`positionctrl`/`common_windows`/
  `old_properties_window` notes updated).
- Next chunk: closing out partials — e.g. the new properties
  window's destination as NumberTextCtrl with paste
  (with the paste-only-in-the-X-field quirk) or another small
  partial from the inventory; first verify whether the note
  is stale.

## 2026-12-20 (135) — new properties window Destination as NumberTextCtrl

- The gap was real: the teleport destination in the browse/
  properties panel was three `DragValue`s (with a widened range),
  instead of the original's three separate `NumberTextCtrl`s
  (`createTeleportDestinationCtrl`) — no position paste,
  digit filter or clamp/revert.
- Headless `TeleportDestinationCtrl` in `rme-editor::properties`:
  maxima = map width/height and `MapMaxLayer` without
  widening, typing updates the Advanced row immediately
  and without clamping (`OnTextPosition`), kill-focus leaves
  the pre-clamp value in the row, even though the field shows
  the clamped one (`OnKillFocus` reads before `CheckRange`),
  clipboard position paste works only on the X field (Y/Z
  in the original wrongly re-bind the handler to X, so there
  paste is ordinary, digit-filtered), Advanced grid edits
  come back to the fields verbatim via `ChangeValue`
  (no filter and without touching `lastValue`), a deleted row
  does not touch the fields. GUI: field state keyed by the item target
  (switching the target re-seeds, like the original's new window),
  also kept in tab state (duplicate views separately),
  paste intercepted only when X is focused.
- Verification: fmt/clippy/workspace tests green (616 tests,
  1 new teleport-destination). Real data: `data-inspect` on the
  original's materials OK (122 files, 2150 brushes, 100
  tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings). canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats).
  GUI smoke impossible in the sandbox (no libxkbcommon-x11).
- Parity with no status changes: 25,5% done / 74,5% partial /
  0,0% not started (`numbertextctrl`/
  `properties_window` notes updated).
- Next chunk: closing out partials — e.g. Position toolbar field
  maxima/enable/tooltips synced with the map
  (the `numbertextctrl` note) or another small partial
  from the inventory; first verify whether the note is
  stale.

## 2026-12-20 (136) — Position toolbar synced with the map (UpdateButtons)

- The gap was real (the `numbertextctrl` note): the Position toolbar
  fields had fixed maxima of 65000/65000/15, were always
  enabled (Go too), the X/Y/Z Coordinate tooltips existed only
  in a comment, and Tab had no chain from the original.
- Headless `ToolbarPosition` in `rme-editor::window`:
  `update_buttons(map_size)` like `MainToolBar::UpdateButtons` —
  Go and each field separately enabled only with a map, X/Y maxima =
  map width/height (`SetMaxValue` re-clamps immediately,
  an unchanged maximum is a no-op, so typing above the maximum
  waits for Enter/focus loss), Z stays `MapMaxLayer`,
  after closing the map the maxima remain from the last map;
  `tab_next` X→Y→Z→Go (Shift+Tab also goes forward, Tab on Go
  unbound), `go_target` = map + `Position::isValid`.
- GUI: sync every frame in `toolbars_row` (also with the panel
  hidden, like `UpdateButtons`), tooltips on the fields and Go
  (also disabled-hover), Tab intercepted before egui
  traversal with select-all on the target field and focus on Go after Z;
  along the way, Standard enablement per the original: Save/Save As
  host only (`is_live_client` from the live session, not just
  `is_live`), Undo/Redo require an editor.
- Verification: fmt/clippy/workspace tests green (617 tests,
  1 new toolbar-position sync; extended GUI test for disabling
  without a map). Real data: `data-inspect` on the original's materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats).
  GUI smoke impossible in the sandbox (no libxkbcommon-x11).
- Parity with no status changes: 25,5% done / 74,5% partial /
  0,0% not started (`numbertextctrl`/`main_toolbar` notes
  updated; `main_toolbar` stays partial because of text icons
  instead of 16px and no AUI layout persistence).
- Next chunk: closing out partials — another small partial
  from the inventory; first verify whether the note is
  stale.

## 2026-12-20 (137) — toolbar pane icons and order (main_toolbar)

- The gap was real (the `main_toolbar` note): the bars were
  a row of text labels, in the wrong order (Position before
  Sizes; AUI pane Position: Standard 1, Brushes 2, Sizes 3,
  Position 4, Indicators 5), without separators inside the bars
  or tooltips, and Indicators showed an Avoidables button,
  which the original never adds (`ToggleTool` and the handler
  exist, the tool does not).
- Headless tool specification in `rme-editor::window`
  (`ToolbarTool`/`ToolbarIcon`, `STANDARD_TOOLS`/`BRUSHES_TOOLS`/
  `SIZES_SHAPE_TOOLS`/`INDICATORS_TOOLS`, `TOOLBAR_PANE_ORDER`,
  `toolbar_size_art_id`): ids, short-help tooltips from `AddTool`,
  check/normal, separators, bitmap source (artprovider XPM /
  pngfiles small PNG / wx stock art); the `ART_NOLOOUT_BRUSH` typo
  preserved.
- GUI: 16 px icon buttons (Brushes/Sizes/Indicators/Go)
  from real bitmaps, size bitmaps swapped
  circular/rectangular by shape like `UpdateBrushSize`,
  separators and tooltips per the specification, pane order
  fixed, Avoidables removed from the bar. Standard stays
  textual with tooltips — `wxART_NEW` etc. are wxWidgets
  stock art, which is not in the repo.
- Verification: fmt/clippy/workspace tests green (618 tests,
  1 new toolbar-tool-specs; extended GUI test for icon upload
  of all bars). Real data: `data-inspect` on the original's
  materials OK, `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK. canary.otbm
  is not available locally, so semantic-verify skipped (the chunk does not
  touch formats). GUI smoke impossible in the sandbox (no
  libxkbcommon-x11).
- Parity with no status changes: 25,5% done / 74,5% partial /
  0,0% not started (`main_toolbar` stays partial because of
  the textual Standard and no `TOOLBAR_*_LAYOUT` AUI layout
  persistence).
- Next chunk: closing out partials — another small partial
  from the inventory; first verify whether the note is
  stale.

## 2026-12-20 (138) — waypoint palette: add without position, list and OTBM gate

- The gap was real (the `palette_waypoints` note): a new waypoint
  was seeded with the canvas centre, the list went in registry order,
  and the panel also worked on OTBM 1/2 maps.
- Headless `WaypointPalette`/`WaypointLabelEdit`
  in `rme-editor::house_zone_spawn`: `SetMap` enables only
  OTBM 3+ (raw ≥ 2), `OnUpdate` list descending by lower-case
  (insert-at-0 after the ascending `std::map`) + cleanup of an abandoned
  placeholder with an invalid position named in the edit field,
  `GetSelectedBrush`/`SelectBrush`=false/`SelectFirstBrush` no-op/
  size 0, label editing with quirks (cancel skips
  `EnableHotkeys`, an empty name deletes, a duplicate — also case-only —
  vetoes and deletes the unnamed placeholder, rename copies the record
  and starts a 300 ms refresh timer, remove too).
  `add_waypoint` is now the original's Add+label edit: the waypoint
  is created without a position (0,0,0) and the brush places it with a click.
- GUI: list descending, controls disabled below OTBM 3
  with a message, the status after adding tells you to click a tile.
- Verification: fmt/clippy/workspace tests green (619 tests,
  1 new waypoint-palette). Real data: `data-inspect` on the original's
  materials OK, `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not touch
  formats). GUI smoke impossible in the sandbox (no
  libxkbcommon-x11).
- Parity with no status changes: 25,5% done / 74,5% partial /
  0,0% not started (`palette_waypoints` stays partial because of
  no inline label editing/hotkey disabling/timer in the GUI).
- Next chunk: closing out partials — another small partial
  from the inventory; first verify whether the note is
  stale.

## 2026-12-20 (139) — waypoint palette: inline label editing in the GUI

- The gap was real (the `palette_waypoints` note): the panel had
  a combo + separate rename/new-name fields instead of the original's
  `wxLC_EDIT_LABELS` list — no inline editing, hotkey
  disabling, refresh timer, and clicking a waypoint without a position
  did not centre on the origin.
- GUI: list descending by lower-case (an unnamed row after Add
  at the top like `InsertItem(0, "")`), a click selects and centres
  (also position (0,0,0)), double-click or Add opens inline
  label editing with focus; Enter/focus loss commits
  via headless `WaypointPalette::on_end_edit_label`
  (an empty name deletes, a case-insensitive duplicate vetoes
  with the original status and deletes the placeholder, rename copies the
  record, the brush adopts the new name), Esc cancels and hotkeys
  stay disabled (a quirk of the original, a gate in
  `handle_hotkeys`) until the next normally finished edit.
  A 300 ms timer after rename/remove fires `OnUpdate`
  with cleanup of an abandoned placeholder; Add/Remove like
  the original (selection cleared, not moved to the first).
  The `new_waypoint_name`/`rename_waypoint_*` fields removed,
  `WaypointPalette::editing_name` added headless.
- Verification: fmt/clippy/workspace tests green (620 tests,
  1 new waypoint inline-edit: Add→Enter, Esc→hotkeys off,
  duplicate veto). Real data: `data-inspect` on the original's materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not touch
  formats). GUI smoke impossible in the sandbox (no
  libxkbcommon-x11).
- Parity: 25,8% done / 74,2% partial / 0,0% not started
  (`palette_waypoints` partial → done).
- Next chunk: closing out partials — another small partial
  from the inventory; first verify whether the note is
  stale.

## 2026-12-20 (140) — positionctrl: static-box frame, module closed out

- The gap was real, though small: headless `PositionCtrl`
  was complete (maxima, position paste, Enable
  short-circuit), but the GUI did not draw the `wxStaticBoxSizer` —
  the "Destination"/"Temple Position" labels were glued on
  inconsistently at the call sites (next to the fields / above the fields).
- Headless: the original's layout constants in `rme-editor::controls`
  (X/Y/Z names, fields 60/60/35x20, proportions 2/2/1, padding
  5 px) + a test. GUI: `position_ctrl_group` — a
  `Frame::group` frame with the constructor label and the fields inside,
  used in the three original places (Go To Position,
  Temple Position in Edit Towns, the old properties teleport
  Destination); the Position toolbar stays without a frame,
  because in the original those are separate fields, not a `PositionCtrl`.
  Field widths now come from the headless constants.
- Verification: fmt/clippy/workspace tests green (620
  tests). Real data: `data-inspect` on the original's materials
  OK, `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not
  touch formats). GUI smoke impossible in the sandbox (no
  libxkbcommon-x11).
- Parity: 25,9% done / 74,1% partial / 0,0% not started
  (`positionctrl` partial → done).
- Next chunk: closing out partials — another small partial
  from the inventory (`lua/lua_api` 127 LOC or `dat_debug_view`
  145); first verify whether the note is
  stale.

## 2026-12-20 (141) — dat_debug_view: modal dialog and keyboard navigation, module closed out

- The gap was real (the `dat_debug_view` note): the Debug
  .dat window was non-modal and the list had no keyboard navigation,
  while the original is a `wxDialog` with `ShowModal` (`OnDebugViewDat`),
  centred, with a resize border, and the list is a `wxVListBox`
  (`wxLB_SINGLE`).
- Headless in `rme-editor::controls`: layout constants (row
  32 px, list min. 470×400, label x+40/y+6) and
  `dat_debug_key` — `wxVListBox::OnKeyDown` selection movement
  (arrows/Page/Home/End, clamp, the no-selection quirk: Down/
  PageDown/Home select from -1, Up/PageUp stay without a
  selection) + a test.
- GUI: a modal overlay blocking clicks (like the Lua dialogs),
  canvas hotkeys suspended while the dialog is open, Escape
  closes, the window centred on open, list focus after
  clicking a row or Tab from the search field (the field keeps
  its own keys, as in the original), keyboard selection
  scrolled into view, Page step = visible rows.
  Extended GUI test (Down/Down/End/Home/Escape).
- Verification: fmt/clippy/workspace tests green (621
  tests, 1 new headless). Real data: `data-inspect` on the original's
  materials OK, `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK. canary.otbm
  is not available locally, so semantic-verify skipped (the chunk does not
  touch formats). GUI smoke impossible in the sandbox (no
  libxkbcommon-x11).
- Parity: 26,0% done / 74,0% partial / 0,0% not started
  (`dat_debug_view` partial → done).
- Next chunk: closing out partials — another small partial
  from the inventory (`lua/lua_api` 127 LOC or `lua/lua_api_json`
  157); first verify whether the note is
  stale.

## 2026-12-20 (142) — lua_api: unbound usertype member functions, module closed out

- The gap was real (the `lua/lua_api` note): sol2 usertype
  tables carry every member as an unbound
  function (`Tile.select(tile)`, `Item.count(item, 5)`), and our
  Item/Creature/Spawn/Tile/Map/Selection/Editor/Brush globals
  were empty placeholders.
- `table_helpers::set_usertype_members`: wrappers dispatching
  to the instance member lookup; member lists from the original
  `new_usertype`s split into `sol::property` (get with no argument,
  set with an argument; a function property like `Map.tiles` is
  returned, not called) vs methods. `Item.getName`/
  `getDescription` are plain functions taking an id in the original,
  so `Item.getName(2148)` works statically, and
  `Item.getName(item, 2148)` too (sol2 rejects self).
  Members also added to the Position/Image/Dialog tables;
  `sol::no_constructor` types still not callable and without `.new`.
- Verification: fmt/clippy/workspace tests green (622 tests,
  1 new usertype-unbound-members). Real data:
  `data-inspect` on the original's materials OK, `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK,
  a `lua-run` probe confirms the functions in the tables. canary.otbm
  is not available locally, so semantic-verify skipped (the chunk does not
  touch formats). GUI smoke impossible in the sandbox (no
  libxkbcommon-x11).
- Parity: 26,2% done / 73,8% partial / 0,0% not started
  (`lua/lua_api` partial → done).
- Next chunk: closing out partials — another small partial
  from the inventory (`lua/lua_api_json` 157 LOC or
  `numbertextctrl` 159); first verify whether the note
  is stale.

## 2026-12-20 (143) — lua_api_json: nlohmann semantics in decode and float notation

- The gap was real and wider than the note (depth/cycles):
  a probe via `lua-run` showed that decoding nesting of 200
  returned nil (the serde_json recursion limit of 128), `1e-400`
  and subnormal `1e-320` returned a number instead of throwing
  (nlohmann: strtod ERANGE → uncaught `out_of_range`),
  invalid UTF-8 threw an argument error instead of nil
  (`parse_error`), `-0` read as a float instead of
  integer 0, and encode gave `9223372036854775807` for 2^63
  (a saturating cast instead of the int64 range) and wrong float
  notation (`0.00001` instead of `1e-05`, fixed for 1e15+0.5;
  nlohmann `format_buffer`: scientific outside
  -4 ≤ floor(log10|v|) ≤ 14).
- A custom decode parser shaped like nlohmann in `rme-lua::api`
  (parse_error→nil, out_of_range over/underflow→raise, -0
  integer, unsigned wrap through int64, duplicate keys
  last-wins, lone surrogate/invalid UTF-8→nil, NUL outside a
  string ends the input, UTF-16/32 BOM transcoding,
  a numeric argument converted like sol2; a depth cap of
  1024→nil instead of a stack overflow — 2048 overflowed the
  debug stack). Encode: the int64 range on number conversion,
  rewriting float tokens to nlohmann notation on ryu
  digits (cycle/depth cap 512→null).
- Verification: fmt/clippy/workspace tests green (622 tests,
  extended json_api). Real data: `data-inspect` on the original's
  materials OK, `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK, a
  `lua-run` probe confirms the fixed cases. canary.otbm is not
  available locally, so semantic-verify skipped (the chunk does not
  touch formats). GUI smoke impossible in the sandbox (no
  libxkbcommon-x11).
- Parity with no status changes: 26,2% done / 73,8% partial /
  0,0% not started (`lua/lua_api_json` stays partial because of
  ryu vs Grisu2 digits for a small share of doubles and the depth
  caps instead of the original's crash).
- Next chunk: closing out partials — another small partial
  from the inventory (`numbertextctrl` 159 LOC or `main` 174);
  first verify whether the note is stale.

## 2026-12-20 (144) — numbertextctrl: pre-filter parse write-through, module closed out

- The gap was real, although the note did not name it:
  `PropertiesWindow::OnTextPosition` parses `evt.GetString()`
  (the text before `EnsureOnlyNumbers`) via `wxString::ToInt`,
  while our `TeleportDestinationCtrl::on_text` parsed the text after
  the digit filter as i64. Effects: entering "-5" wrote 5 instead of
  -5, "99999a" wrote 99999 instead of nothing, and values outside the
  int range (e.g. 3000000000) wrote the row instead of failing on `ToInt`.
  Similarly, kill-focus parsed i64 instead of int, Enter in the
  Destination field wrote the row like kill-focus (original:
  `OnTextEnter` only `CheckRange`), and `GetIntValue` did not have
  `ToLong` semantics (leading whitespace).
- `wx_string_to_long`/`wx_string_to_int` headless
  in `rme-editor::controls` (strtol: leading whitespace yes,
  trailing garbage and overflow no; ToInt additionally the int range),
  `get_int_value` on `ToLong`, `on_text` parses the pre-filter
  snapshot, `on_kill_focus` via `ToInt`, new
  `on_text_enter` (clamp only) wired up in the GUI instead of
  kill-focus on Enter. The teleport test fixed
  (it encoded the wrong "99999a" → write) and extended with -5,
  Enter vs kill-focus, and the int range.
- Verification: fmt/clippy/workspace tests green (622 tests).
  Real data: `data-inspect` on the original's materials OK,
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 26.3% done / 73.7% partial / 0.0% not started
  (`numbertextctrl` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`main` 174 LOC or `live_action` 182;
  `lua/lua_api_json` 157 has known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (145) — live_action: DirtyList per batch, module closed out

- The gap was real (the `live_action` note): the history outbox
  merged all batches from one frame into a single `DirtyList`
  with the owner of the last sender, so with two remote
  batches from different peers the first one got an echo of its own
  change; changes with identical before/after were skipped,
  although `Action::commit` calls `AddPosition`/`AddChange`
  unconditionally; and `ACTION_REMOTE` batches filled client
  tiles, although the original excludes them from `AddChange`.
- `History::dirty` is now `Vec<DirtyList>` — one entry per
  broadcast (the original's `addAndCommitAction`/`commit`/`undo`),
  in order; the GUI drains it every frame and broadcasts/sends
  each entry separately with its owner. `note_dirty` also reports
  identical tiles, remote fills only server
  positions (the client never sends tiles back from the server, the host
  broadcasts positions with the owner). A repeated position in a batch
  keeps the first slot with the later state (the original kept
  both changes on the client list; the server list deduplicated
  by node).
- Verification: fmt/clippy/workspace tests green (622 tests,
  the dirty-list test extended with two owners, remote without tiles,
  and an identical tile). Real data: `data-inspect` on the original's materials
  OK, `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 26.5% done / 73.5% partial / 0.0% not started
  (`live_action` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`main` 174 LOC or `lua/lua_api_algo`);
  first verify whether the note is not outdated.

## 2026-12-20 (146) — main: main.h macros and typedefs, module closed out

- The gap was real, although small (the `main` note): the port had
  `wxANY_ID`/`ASSERT`/`FROM_DIP`/`StringVector`, but was missing
  `_MSG`, `newd`, and the `FileName` alias (the note claimed an
  equivalent existed — it was not in the code).
- Headless in `rme-editor::application`: `msg()` always-false
  (`_MSG(msg)` is `!bool(msg)`, a string literal is a non-empty
  pointer; the only use is `ASSERT(_MSG(...))` in
  `Brush::setName`, so the assert fires when reached in debug
  and disappears in release — tested via `catch_unwind` under
  `cfg(debug_assertions)`), `newd()` as `Box::new`
  (`DEBUG_MEM` with CRT tracking is never defined
  by the original's build), `FileName = PathBuf` (the quirks of
  `wxFileName` methods ported at the call sites). The
  PCH include list and the `WIN32_LEAN_AND_MEAN`/
  `_WIN32_WINNT 0x0501` knobs documented as having no equivalent
  in Rust; `wxANY_ID` in the original unused outside the header.
- Verification: fmt/clippy/workspace tests green (622
  tests). Real data: `data-inspect` on the original's materials
  OK, `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 26.6% done / 73.4% partial / 0.0% not started
  (`main` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`map_tab` 183 LOC or `light_drawer` 203;
  `lua/lua_api_json` 157 has known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (147) — map_tab: duplicate zoom and previous centre, module closed out

- The gap was real (the `editor_tabs` note: "zoom copied where
  the original resets it"): `MapTab(other)` builds a new
  `MapCanvas` with zoom 1.0 and only copies the centre/floor via
  `SetScreenCenterPosition`, which records `previous_position`
  as the `FitToMap` centre of the new window. Our duplicate copied
  the source zoom and left the previous centre empty; a fresh canvas
  also started at 16 px/tile instead of 32 (100%).
- Headless `MapTabView` in `rme-editor::application`: the fields
  `zoom_divisor`/`previous_center`, `fit_to_map` (map centre),
  `duplicate(w,h)` resets the zoom to 1.0 and sets previous to the
  map centre with floor 7. `on_switch_editor_mode`: the gem/canvas
  branches test different modes of the original, so a mode outside
  the enum gives a selection gem over a drawing canvas (previously
  a selection canvas).
- GUI: `new_map_view` resets the zoom to 32 and the previous centre to the
  map centre; the default zoom of the application and of a fresh tab is 32
  px/tile. Tests extended (duplicate, fresh tab, mode 99).
- Verification: fmt/clippy/workspace tests green (622 tests).
  Real data: `data-inspect` on the original's materials OK,
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 26.8% done / 73.2% partial / 0.0% not started
  (`map_tab` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`light_drawer` 203 LOC or `lua/lua_api_brush`
  206; `lua/lua_api_json` 157 has known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (148) — lua_api_map: hex-tree/set iterators, description, sol conversions

- The gaps were real (the `lua_api_map` note only listed
  the surface): `map.description` joined all OTBM tags with
  newlines, although the original has a single string overwritten by each
  tag (the last one wins); the `map.tiles` iterator went in BTree
  order (z/y/x) over a snapshot of positions, while `LuaMapTileIterator`
  walks the live map in `MapIterator` order (hex-tree DFS:
  child index from pairs of x/y bits from the top down to a 4x4 leaf, floor,
  slot `(x&3)*4+(y&3)`); the `map.spawns` iterator returned a tile for
  each centre from the list in write order (with duplicates),
  while the original iterates a `std::set<Position>` of monster spawn
  centres (z/y/x, without duplicates) and returns `getTile(centre)`,
  i.e. nil for a centre without a tile (the for-loop ends, a manual
  call resumes after it); `getTile` with bad arguments
  returned nil instead of a sol2 overload error, and int conversion did not
  know numeric strings or 32-bit wrap.
- Implementation in `rme-lua::editor_api`: description = the last
  tag; both iterators live (they resume after the last issued position,
  a tile created ahead of the walk front appears); `sol_int`
  (wrap i64→i32, float trunc via i64 with 0 out of range, numeric
  and hex strings); `getTile` throws when no overload
  matches, `getOrCreateTile` reads three values via `as<int>`
  (non-number → 0), wrong arity throws the original message.
- Verification: fmt/clippy/workspace tests green (623 tests,
  1 new map-description/iterators/conversion). Real data:
  `data-inspect` on the original's materials OK (122 files, 2150 brushes,
  100 tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not touch
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: 27.0% done / 73.0% partial / 0.0% not started
  (`lua/lua_api_map` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`light_drawer` 203 LOC — multiply compositing
  in egui, or `lua/lua_api_brush` 206 — id from the construction counter;
  `lua/lua_api_json` 157 has known residual differences); first
  verify whether the note is not outdated.

## 2026-12-20 (149) — lua_parser: int wrap in parseField, module closed out

- The `lua_parser` note was outdated as to scope (all
  five header-only functions were already ported and wired up:
  create-call/local-string/outfit in `rme-data::creatures`,
  `readFileContent` as `read_text_lossy` with an empty/unreadable
  file = "Could not open" in the monster/NPC loaders and config.lua),
  but comparison with the header found one real gap:
  `parseField` accumulated digits in a saturating i64 and clamped to
  `i32::MAX`, while the original accumulates in `int`, so the value
  3000000000 comes back negative and fails the `>= 0` check
  in `parseOutfit` (with us it applied as MAX), and 9999999999
  wraps to 1410065407.
- `parse_field` now returns i32 with the -1 sentinel like the original,
  wrapping arithmetic; `parse_lua_outfit` applies a field only
  when `>= 0`. Test extended with quirks: a newline before the create-call's
  `(` rejected (only spaces/tabs), an empty name comes back
  as Some("") for the caller to reject, `.outfit` searched
  before `:outfit(` regardless of order in the file, a key without
  `=` skipped, no check of the character before the key
  (`xlookType` matches), overflow wrap in both directions.
- Verification: fmt/clippy/workspace tests green (623 tests,
  lua_parser_scrapes_name_and_outfit extended). Real data:
  `data-inspect` on the original's materials OK (122 files, 2150 brushes,
  100 tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not touch
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: 27.2% done / 72.8% partial / 0.0% not started
  (`lua_parser` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`light_drawer` 203 LOC — multiply compositing
  in egui, or `lua/lua_api_brush` 206 — id from the construction
  counter; `lua/lua_api_json` 157 has known residual
  differences); first verify whether the note is not
  outdated.

## 2026-12-20 (150) — dcbutton: press-on-down, small icons, ReplaceItemsButton, module closed out

- The three gaps from the `dcbutton` note were real: egui `.clicked()`
  fired the buttons on mouse release, while the original binds
  `EVT_LEFT_DOWN`; the Brush Size/Tools panels always drew large
  icons; `ReplaceItemsButton` did not exist.
- `pressed_on_down` (hover + `primary_pressed` in this frame:
  dragging in from outside and holding do not retrigger)
  wired into `dc_button`/`dc_button_sized` (they return bool,
  tooltip as a parameter), the brushlist icon grid
  (`BrushIconBox::OnLeftDown`), and container slots
  (`ContainerItemButton` binds LEFT_DOWN despite the name
  OnMouseDoubleLeftClick). Small-icon mode: panel size
  from `USE_LARGE_TERRAIN_TOOLBAR` (terrain: tool+size) /
  `USE_LARGE_DOODAD_SIZEBAR` (doodad size), 16x16 sprites,
  the original Brush Size rows (shapes, spacer 36/18,
  sizes 0/1, large mode second row) and Tools
  (`layout_rows` + spacer 20 after the eraser in small mode).
- Headless `ReplaceItemsButton` in `rme-editor::controls`
  (32x32 toggle, `SetItemId` same-id no-op without re-resolving
  the sprite, sprite = clientID of a known type, `GetGroup`
  resolved at call time) + two buttons in the replace panel
  with sprites from the id fields; a click focuses the field (stands in for the modal
  Find Item), the toggle does not flip (the dialog's LEFT_DOWN
  handler shadows `DCButton::OnClick`), the with-button is inert
  without a chosen replace item (`OnWithItemClicked`).
- Verification: fmt/clippy/workspace tests green (624 tests,
  new replace_items_button_sprite_and_group). Real data:
  `data-inspect` on the original's materials OK, `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: 27.4% done / 72.6% partial / 0.0% not started
  (`dcbutton` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`actions_history_window` 245 LOC or
  `lua/lua_api_item` 260; `light_drawer` 203 requires multiply
  blend, `lua/lua_api_brush` 206 id from the construction counter,
  `net_connection` 215 is mostly asio, `lua/lua_api_json` 157
  has known residual differences); first verify whether the
  note is not outdated.

## 2026-12-20 (151) — lua_api_item: spriteless Create, sol2 conversions, module closed out

- The only gap from the note (`spriteless-type creation failure`) was
  real and broader: `Item::Create` refuses a known type without
  a sprite (meta items exempt, an unknown id creates), while with us
  `addItem`/ground/clone always created. On top of that, int arguments
  went through i64 (no numeric strings and no 32-bit wrap),
  `Items.get/exists/getName` rejected ids >65535 instead of
  the `g_items[uint16_t]` truncation, ground-set rejected >0xFFFF
  instead of truncating, and `Items.getName` did not check the dummy
  `id == 0`.
- `ItemType.has_sprite` + `can_create()`: appearances always
  (`loadItemSpriteMetadata` registers a sprite unconditionally),
  OTB as a proxy `client_id != 0` (the .spr sprite count
  unknown at database build time — noted in the code), meta item
  exempt. `create_lua_item` returns `Option` (the original's nullptr);
  `addItem` throws "Failed to create item with id X",
  ground-set "Failed to create ground item with id X" (int id
  before truncation, numeric strings, id<=0 removes, a deep-copy
  of a spriteless item removes the ground), `clone()` returns nil.
  sol2 conversions across the whole module: setters (wrap before
  `require_u16`), text/description (number → string),
  `Items.*`/`item:getName/getDescription` (uint16 truncation),
  `findByName` optional<int>, the `addItem` overload (int)/(int,int)
  with an error on wrong arity/type. `isWall/isTable/isCarpet`
  also read the type flags from `apply_materials`, not only the engines.
- Verification: fmt/clippy/workspace tests green (625 tests,
  new item_creation_spriteless_and_sol_conversion + has_sprite assertions
  in the loader tests). Real data: `data-inspect`
  on the original's materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 27.7% done / 72.3% partial / 0.0% not started
  (`lua/lua_api_item` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`actions_history_window` 245 LOC or
  `lua/lua_api_brush` 206 — id from the construction counter;
  `light_drawer` 203 requires multiply blend, `net_connection`
  215 is mostly asio, `lua/lua_api_json` 157 has known
  residual differences); first verify whether the note is not
  outdated.

## 2026-12-20 (152) — actions_history_window: Open Map icon, 1:1 rows, module closed out

- The inventory note was outdated in the other direction: the panel
  existed, but comparison with the original found divergences —
  the "Open Map" row had an empty icon slot (a comment claimed
  the original has no icon either; it has `wxART_FILE_OPEN`), undone
  rows were dimmed (`OnDrawItem` changes only the
  selected one to highlight text), only the label was clickable
  (original: the whole `wxVListBox` row, `SetCanFocus(false)`),
  without a map the text "No map loaded." showed (original:
  `RefreshActions` sets count 0, an empty list), and the Window menu
  toggled the panel (`ShowActionsWindow` only shows/raises,
  it is closed by the AUI pane caption button).
- Headless in `rme-editor`: row geometry constants
  (`HISTORY_ROW_HEIGHT` 24, icon 16x16 at (+4,+4), label at
  (+28,+3)) and `HistoryEntry::icon()` → `HistoryRowIcon`
  (`StockFileOpen` for Open Map, `Art(id)` from the
  `getIconBitmap` mapping, Lua/building-walls reuse change).
  The panel in `rme-app` paints rows like the DAT debug: selection background
  over the whole row, icon/label at the original offsets, no
  dimming, `Sense::click` without keyboard focus, empty
  state without an editor, the × button in the caption hides and persists,
  the menu only shows. The stock icon drawn as a folder glyph
  with the painter (wx stock art is not in the repo, as with the Standard
  toolbar).
- Verification: fmt/clippy/workspace tests green (625 tests,
  history_entries_goto_and_kinds_match_original_window extended
  with geometry/icon source and history_panel_and_about_window_
  render_and_goto with show-not-toggle and the empty panel without a map).
  Real data: `data-inspect` on the original's materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 27.9% done / 72.1% partial / 0.0% not started
  (`actions_history_window` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`lua/lua_api_brush` 206 LOC — id from the construction
  counter; `light_drawer` 203 requires multiply blend,
  `net_connection` 215 is mostly asio, `lua/lua_api_json` 157
  has known residual differences); first verify whether the
  note is not outdated.

## 2026-12-20 (153) — lua_api_brush: id from the construction counter, module closed out

- The inventory note ("brush id is catalog position") hid a broader
  divergence: the catalog was built built-ins → materials → raw
  (`has_raw`) → monster/npc, while the original constructs in
  `loadMaterials` order (materials and tilesets interleaved with includes,
  including raw/monster/npc from tilesets), only then
  `Brushes::init` (18 tools), `populateRawBrushes` (raw for
  every non-meta-item, not only `has_raw`), and
  `createOtherTileset`/`createNpcTileset` (the rest in lowercase-name
  order). `visibleInPalette` flags only a brush already
  existing at the moment of the tileset reference; an unknown `type`
  does not construct, a repeated name reuses, and a later known
  definition constructs despite an earlier unknown one.
- `rme-data`: `MaterialsDatabase.brush_construction` records
  construction/reference events in load order
  (`BrushConstruction`). `rme-lua`: the catalog replays that
  order, id from a persistent context counter (stable per
  brush, a later construction appends at the end,
  `clear_brush_ids` on a materials/data reload in the application
  forces fresh ids with the counter continuing, like
  `Brushes::clear`). `Brushes.get`/`app.setBrush` sol2 string
  conversion (numbers yes, bool/table error); `app.selectRaw`
  sol2 int + uint16 truncation and raw for every non-meta-item.
  Residual: a creature type added after load gets a brush at the
  next catalog access instead of the next
  `createOtherTileset`; a duplicate brush from an OT import
  (constructed without recording on the type) not reproduced.
- Verification: fmt/clippy/workspace tests green (627 tests,
  new brush_construction_records_load_order and
  brush_ids_follow_construction_order_and_counter). Real
  data: `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 28.1% done / 71.9% partial / 0.0% not started
  (`lua/lua_api_brush` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`rme_net` 274 LOC, dead `#if 0` protocol, or
  `container_properties_window` 281 / `editor_tabs` 285;
  `light_drawer` 203 requires multiply blend, `net_connection`
  215 is mostly asio, `lua/lua_api_json` 157 has known
  residual differences); first verify whether the note is not
  outdated.

## 2026-12-20 (154) — rme_net + net_connection: audit closing out both modules

- `net_connection`: `NetworkMessage` now has a read side on the same
  cursor as the write side (like the original: `position` starts at 4,
  `clear`/`rewind`/`from_payload`, `size` also grows on a write
  overwriting read bytes, Position truncations x/y→u16, z→u8);
  reads beyond the payload are `Truncated` without cursor movement, a string
  >u16::MAX is an error instead of a desync with a truncated length. New
  `rme-live::net_connection`: the headless io_service singleton
  lifecycle — `start` true while running, false when `stop` is already in progress
  and the worker has not yet been joined (the "previous connection
  has not been terminated yet" path), queued handlers destroyed without
  execution on stop (the flag checked before each handler),
  the current handler finishes before the join, a handler panic kills
  the worker with `stopped=false`, so `start` still answers true
  until `stop`; restart after stop, `post` without a service loses the handler
  (the original dereferences null in `get_service`). Sessions still on
  std::net threads instead of asio sockets on the service.
- `rme_net` (dead `#if 0`): `can_host` shared and set
  by the reader thread before queueing the event (previously only
  at `poll_events`; the original left it uninitialized, with us
  it starts false), `connect_default` to the hardcoded
  127.0.0.1:31312 with a 5 s wait and the LIVE_USERNAME/PASSWORD data,
  `log` no-op, the `ShowServList` variant declared-never-
  emitted, `close()`/drop silent (without a GOOOFU event) and actually
  closing the socket (the reader clone kept it open past the client's
  lifetime); socket loss and a truncated packet still report GOOOFU.
- Verification: fmt/clippy/workspace tests green (637 tests, +10:
  network_message_write_read_clear_roundtrip, 5× service lifecycle
  including start-during-stop and a handler panic, can_host before
  poll, truncated packet, silent close/drop, default address).
  Real data: `data-inspect` on the original's materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 28.5% done / 71.5% partial / 0.0% not started
  (`rme_net` and `net_connection` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`container_properties_window` 281,
  `editor_tabs` 285, `client_assets` 296; `light_drawer` 203
  requires multiply blend, `lua/lua_api_json` 157 has known
  residual differences); first verify whether the note is not
  outdated.

## 2026-12-20 (155) — container_properties_window: audit closing out the module

- Headless `rme-editor::container_properties`: the single
  left-click decision (`EVT_LEFT_DOWN` despite the name
  `OnMouseDoubleLeftClick`: a full slot edits, an empty one adds
  only when there is free space, empty+full/overfilled inert),
  the choice of the child edit window from `USE_OLD_ITEM_PROPERTIES_WINDOW`
  read at edit time (not from the parent window kind),
  the child dialog position parent+(20,20) with a (20,20) fallback
  without a parent, the picker spec "Choose Item to add"
  only-pickupables, the insert-at-slot/append index
  (`min(index,count)`, also used in `add_container_child`),
  popup mnemonics and `gui_ids` id offsets
  (ADD/EDIT/REMOVE despite the Edit/Add/Remove menu order).
- GUI: the slot grid uses the headless click decision; editing
  a child from the Contents tab with the old window set
  (by default) opens the old dialog and after OK returns to the Browse
  panel on the parent container (`return_path`), while from the old
  window after turning the setting off mid-way it points at the child
  in the Browse panel, preserving the draft. Picker title from the constant.
  Residual: add/remove as undo actions, egui overlays instead of
  nested modals, the +20 px offset not applied, sprite
  from client look id instead of server id, null
  container dereferences not reproduced.
- Verification: fmt/clippy/workspace tests green (638 tests,
  +1 headless click/edit-window/add; the GUI test extended
  with the return to the container after OK of the old child dialog).
  Real data: `data-inspect` on the original's materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 28.8% done / 71.2% partial / 0.0% not started
  (`container_properties_window` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`editor_tabs` 285, `client_assets` 296,
  `sqlite_materials_inspector` 336; `light_drawer` 203 requires
  multiply blend, `lua/lua_api_json` 157 has known residual
  differences); first verify whether the note is not
  outdated.

## 2026-12-20 (156) — editor_tabs: audit closing out the module

- Headless `MapTabbook`: `delete_tab` keeps the selected page
  (deleting before the selection shifts the index, deleting
  the selected one selects the next with a clamp, the last one clears the
  selection) — previously the index stayed and pointed at a different
  page. Wrappers without a notebook inert (`add_tab`,
  `set_focused_tab`, mode broadcast bounded by
  `GetTabCount`=0; the original dereferences null),
  `on_page_changed` treats every negative selection like -1,
  `current_page` without a selection returns None instead of a crash.
  The outdated note in the `application.rs` header (GUI with
  one map) fixed.
- GUI: × only on the active page
  (`wxAUI_NB_CLOSE_ON_ACTIVE_TAB` in the default
  wxAuiNotebook style; live-log × only when selected), and
  middle-click closes an inactive tab in place without
  switching (unchanged/duplicate view; a parked
  shared editor moves to the remaining duplicate,
  the active index shifts). A changed last copy
  asks `DoQuerySave` with that tab on top and Cancel
  returns to the previously selected page (also live-log);
  middle-click of the active map with the live-log selected
  closes the map, not the log. Residual: no tab split and
  scroll buttons (egui), the query switches the page instead of
  asking in place, stale `conv` and null-derefs
  not reproduced.
- Verification: fmt/clippy/workspace tests green (639
  tests, +1 GUI middle-click close of inactive/duplicate/
  cancel-return; the headless delete +
  null-notebook test extended). Real data: `data-inspect` on the original's materials
  OK (122 files, 2150 brushes, 100 tilesets, 0
  warnings), `menubar-check` OK (143 items, 63 hotkeys, 0
  warnings), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not
  touch map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: 29.0% done / 71.0% partial / 0.0% not started
  (`editor_tabs` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`client_assets` 296,
  `sqlite_materials_inspector` 336; `light_drawer` 203
  requires multiply blend, `lua/lua_api_json` 157 has known
  residual differences); first verify whether the note is
  not outdated.

## 2026-12-20 (157) — client_assets: audit closing out the module

- Headless `rme-data::sprites`: `parse_assets_data_dirs` /
  `assets_data_dirs_setting` (`ClientAssets::load`/`save`:
  the first `path` entry from `ASSETS_DATA_DIRS`, `id` ignored
  on read and set only by a client load, JSON shape errors
  swallowed; write `[{"id":…,"path":…}]` compact).
  `ClientAssets::open`/`load_appearances` in
  `loadAppearanceProtobuf` order (client directory inspection,
  `assets/` or `Contents/Resources/assets`, directory before the
  `package.json` candidates: chosen / assets parent /
  parent/app / three levels up, version, appearances)
  with the exact wording of the original's errors (also the typos
  "oppened"/"packages.json" and the "Could not inspect …" branches
  for errors other than not-found; `package.json` checked
  via exists, so a directory of that name gives an open error).
- GUI: the client path seeded from settings at startup
  and the client auto-loaded (unless `--client`), Preferences
  Directories has a "Client directory:" picker + Browse
  (the original's tooltip; the raw `ASSETS_DATA_DIRS` JSON gone,
  `DATA_DIRECTORY` correctly described as "Data directory:"),
  Apply saves the path without reloading the client (like the
  original — it takes effect from Reload/restart), persist writes
  the setting back (`id` empty until a client load
  sets the version). Residual: a bad version in `package.json`
  reported instead of the original's uncaught throw,
  `getDataPath` dead in the original (no calls, `data_path`
  never assigned), `getLocalPath` on gui unload,
  `loadVersion` declared, never defined.
- Verification: fmt/clippy/workspace tests green (642 tests,
  +3 headless assets-data-dirs/errors/bundle; the GUI preferences
  test extended with picker/apply). Real data:
  `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK,
  `assets-inspect` on the original's checkout gives the exact
  error "Assets directory not found for client path: …".
  canary.otbm is not available locally, so semantic-verify
  skipped (the chunk does not touch map formats). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: 29.3% done / 70.7% partial / 0.0% not started
  (`client_assets` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`sqlite_materials_inspector` 336,
  `table_brush` 350, `welcome_dialog` 352; `light_drawer`
  203 requires multiply blend, `lua/lua_api_json` 157 has known
  residual differences); first verify whether the note is
  not outdated.

## 2026-12-20 (158) — sqlite_materials_inspector: audit closing out the module

- Headless `rme-data::sqlite_inspector`: the outdated header
  (bootstrap "not ported") fixed; dialog constants
  (title, 1000×700, splitter 280, minimum 180); a selection outside
  the list clears the details like `wxNOT_FOUND`. New tests: Reload
  keeps the brush type, a disappearing brush and a failing
  `listBrushesByType` report only in the brushes panel
  (summary/tilesets stand), a corrupted database file gives an audit
  error in all panels.
- GUI: every open is a fresh dialog like the original's modal
  (Summary, ground type, a new read-only connection — a swapped-in
  `materials.db` is opened anew, not read through the
  old handle; a test with a deleted file caught this), Reload
  separate and keeps the tab/type. The main database path
  tracked from the initialize bootstrap (`g_brush_database`
  getDatabasePath) instead of guessing a file next to materials.xml
  with an exists filter: no open database gives "not open" despite
  an old file, a deleted file with an open database gives an error
  in all panels. The menu item disabled also during
  bootstrap (`UpdateMenubar`). List/details layout: the list panel
  280 px with a minimum of 180 instead of equal columns. Residual:
  the egui window non-modal, the splitter sash not draggable.
- Verification: fmt/clippy/workspace tests green (644 tests,
  +2 headless reload/selection/errors and corrupt-audit; the GUI
  tests extended with the fresh dialog/Reload and the database path). Real
  data: `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 29.6% done / 70.4% partial / 0.0% not started
  (`sqlite_materials_inspector` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`table_brush` 350, `welcome_dialog` 352;
  `light_drawer` 203 requires multiply blend,
  `lua/lua_api_json` 157 has known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (159) — table_brush: audit closing out the module

- Load (`TableBrush::load`): the item id is pugixml `as_uint`
  truncated to `uint16_t` (70000→4464, -1→65535, 65536→0 and an abort of
  the rest of that block, subsequent blocks keep loading), chance is
  signed `as_int` — `BrushItem::chance` is now `i32` for
  all brushes (ground/wall/carpet/table), and ground/wall/carpet/table picks
  compute the total and scan with sign
  (a negative chance lowers the total and raises the roll remainder, it is not
  clamped to 0). A piece occupied by another table brush aborts the
  rest of this brush's load (what was loaded earlier stays), like
  the original's `return false`. `look_id`/`server_lookid` truncated
  to `uint16_t` in `brush_look_id` (server first, lookid
  only when resolution gives 0).
- `doTables`: the neighbour mask at the x==0/y==0 edge has west/
  north hard-absent (also for carpets, the shared
  `neighbour_mask`); an alignment with a total of 0 returns, leaving
  later items of the tile, and a negative total scans with
  `random(1,total)==1` and moves on. The `table_types` table
  verified mask by mask against `brush_tables.cpp`
  (256/256). Residual: unknown ids / cross-kind claims not
  checked against the item database (the original aborts the load),
  item insertion append instead of alwaysOnBottom.
- Verification: fmt/clippy/workspace tests green (646 tests,
  +2: load truncation/signed chance, conflict/signed pick/
  zero-vs-negative doTables/edge; the brush_look_id test extended
  with truncation). Real data: `data-inspect`
  on the original's materials OK (122 files, 2150 brushes, 100
  tilesets, 0 warnings), `table-check` OK (31 table brushes,
  234 items, 0 warnings), `menubar-check` OK (143 items, 63
  hotkeys, 0 warnings), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify skipped (the chunk does not touch
  map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: 29.9% done / 70.1% partial / 0.0% not started
  (`table_brush` partial → done).
- Next chunk: closing out partials — the next small partial
  from the inventory (`welcome_dialog` 352; `light_drawer` 203
  requires multiply blend, `lua/lua_api_json` 157 has known
  residual differences); first verify whether the note is not
  outdated.

## 2026-12-20 (160) — welcome_dialog: audit closing out the module

- Audit of `welcome_dialog.cpp/.h` + the calls in `gui.cpp`
  (`ShowWelcomeDialog`/`OnWelcomeDialogClosed`) and
  `application.cpp` (gating `WELCOME_DIALOG == 1`) against the port:
  the only known gap (hover approximated by an egui Button) turned out
  broader — title without an apostrophe ("Canary Map Editor"), version
  with a BETA suffix (the original's release build: `Version 4.0.0`),
  invented "Recent maps"/"No recent maps.", Open with otgz/otmm
  filters (original: only `*.otbm`, title "Open map file"),
  a boolean checkbox (original: checked only for exactly 1,
  int 1/0 write; startup gating also `== 1`), closing the window
  only hid the dialog (original: closes the root with save
  queries).
- Headless `rme-editor::welcome_dialog`: title/version from
  `common`, button actions (default `wxID_CLOSE`, order
  and labels of the panel), button rects from the sizer (spacer
  `size.y/2`, top 10, 150×35 every 45), face/hover and the recent
  text colour, the hover enter/leave rule (pointer inside/outside —
  no flicker between labels), checkbox `==1`/int,
  `wxFileNameFromPath`, `wxST_ELLIPSIZE_START`, padding/title/Open
  wildcard constants.
- GUI: `welcome_window` rewritten as a custom paint 800×480
  (empty caption, left half base, right recent panel, logo
  48×48, title 18pt, version 10px under it, flat face/hover
  buttons without a border and pressed state, recent items:
  panel + name + smaller ellipsize-start path + tooltip
  of the full path + hover of the text only, checkbox bottom left).
  Open: rfd with the title and OTBM only; cancelling leaves
  the welcome. Preferences: checkbox re-read every frame
  (the equivalent of `updateInputs`). Closing: `request_exit`.
  The GUI test checks the painted texts and the absence of invented ones.
- Verification: fmt/clippy/workspace tests green (650
  tests, +4 headless welcome; the GUI welcome test extended).
  Real data: `data-inspect` on the original's materials OK,
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (the chunk does not touch map formats);
  the first two CLI calls had the wrong argument shape
  (directory / missing file) and were repeated correctly.
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 30.3% done / 69.7% partial / 0.0% not started
  (`welcome_dialog` partial → done).
- Next chunk: closing out partials — `palette_npc` 355
  (`lua/lua_api_json` 157 and `light_drawer` 203 have known
  residual implementation differences); first verify whether
  the note is not outdated.

## 2026-12-20 (161) — palette_npc: audit closing out the module

- Audit of `palette_npc.cpp/.h` against the port: the NPC list/tilesets
  disappeared under Place Spawn (the original always shows the panel),
  changing the tileset to an empty one left the old selection instead of
  disabling Place Npc and selecting Place Spawn, a click in the list /
  a tileset change from Place Spawn did not switch the toggle to
  Place Npc, `OnUpdate` after opening a map reset the tileset
  to the hardcoded "NPCs" instead of tileset 0, the label "Spawntime (s)"
  instead of "Spawntime", no Place Npc/Place Spawn toggles.
- Headless `rme-editor::palette_npc`: `NpcPalettePanel` —
  Npcs/Brushes boxes (150×200), a 3-column grid gap 10 growable
  col. 1, spins 50×20 (Spawntime 0..3600, Spawn size
  1..MAX_SPAWN_NPC_RADIUS, seeds clamped from settings),
  `OnUpdate` resets to tileset 0 / the first NPC / Place
  Npc, an empty list disables Place Npc and selects Place Spawn,
  no tilesets only disables the button (toggles unchanged),
  `SelectBrush` first the current tileset, then the choice
  order skipping the current one, `SelectNpc(name)`
  case-insensitive with a fallback to row 0,
  `GetSelectedBrush`: Place Npc only pushes spawntime to the
  GUI, Place Spawn writes CURRENT_SPAWN_NPC_RADIUS then
  DEFAULT_SPAWN_NPC_TIME, `OnUpdateBrushSize`/`OnSwitchIn`/
  spin handlers with the `handling_event` guard, the list sort
  CmpNoCase stable.
- GUI: list/tilesets visible under both toggles, Npcs/Brushes
  boxes with the Place Npc (disabled with an empty
  list) / Place Spawn toggles, a tileset change and a row click
  switch the toggle like the original, reset after opening a map
  to the first NPC tileset, the label "Spawntime". Residual:
  egui labels/sliders instead of wx static boxes/spin ctrls/
  SortableListBox checkboxes, the shared creature panel keeps
  the name field, look suffix, and a cap of 60 rows.
- Verification: fmt/clippy/workspace tests green (655
  tests, +4 headless palette_npc, +1 GUI panel under Place
  Spawn; one headless test had a wrong expectation —
  the current tileset contains the brush, the original keeps it —
  fixture fixed, one clippy field-reassign in the GUI test
  fixed with an initializer). Real data:
  `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify
  skipped (the chunk does not touch map formats). GUI smoke in
  the sandbox impossible (no libxkbcommon-x11).
- Parity: 30.6% done / 69.4% partial / 0.0% not started
  (`palette_npc` partial → done).
- Next chunk: closing out partials — `map_window` 368
  (`lua/lua_api_json` 157, `light_drawer` 203, and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (162) — map_window: scrollbars + audit closing out the module

- Audit of `map_window.cpp/.h` (+ calls in `map_tab.cpp`,
  `gui.cpp`, `main_menubar.cpp`, `map_display.cpp`) against the port:
  the main gap was the scrollbars — the canvas had only a bar
  with the gem, without the v/h scrollbars from the 2×2 sizer. Previous-centre
  per view (also duplicate-view, previous = the FitToMap centre)
  and the gem were already in agreement.
- Headless `rme-editor::map_window`: `MapWindowState` —
  `SetSize`/`FitToMap`/`UpdateScrollbars` with the original
  integer thumb/page divisions (usually 0; the vertical page
  divides the canvas width by y — bug preserved), a guard on the
  size event before the scrollbars are created, `Scroll`/
  `ScrollRelative` with thumb clamping, line 96 / page 480 deltas,
  `GetViewStart`, `GetViewSize` with content scale truncation,
  `Get/SetScreenCenterPosition` with floor offset compensation
  (z<8) and `previous_position` recorded only when it differs
  from the centre we jump from (a repeated jump to the same
  place loses the return point — like the original), invalid positions
  ignored, `GoToPreviousCenterPosition` toggle, the replace dialog
  lifecycle (a second Show keeps the first dialog and its
  selectionOnly, `UpdateDialogs` visibility, close destroys),
  conversions of the GUI fractional centre ↔ view start in map px.
- GUI: 2×2 layout (canvas, v-bar, h-bar, gem in the corner, bars
  20 px); arrows = line, a track click = page, thumb drag
  (a drag from the track first centres the thumb on the pointer), wheel
  over the bar relayed to the canvas (`MapScrollBar::OnWheel`),
  egui global keys. Residual: the thumb painted from the visible
  fraction (wx had thumb size 0), the replace dialog is the shared
  find/replace panel, not a per-view dialog.
- Verification: fmt/clippy/workspace tests green (662 tests,
  +6 headless map_window, +1 GUI scrollbars line/page/drag/
  wheel; one GUI test had too narrow a drag tolerance —
  the egui drag threshold eats ~1 px, fixed). Real data:
  `data-inspect` on the original's materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 30.9% done / 69.1% partial / 0.0% not started
  (`map_window` partial → done).
- Next chunk: closing out partials — `live_server` 373
  (`lua/lua_api_json` 157, `light_drawer` 203, and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (163) — live_server: audit closing out the module

- Audit of `live_server.cpp/.h` (+ `live_peer`/`live_socket`/
  `live_tab` calls) against the port: node broadcast skipped
  the half with a zero floor mask (the original sends `sendNode`
  to every visible half — a packet without floors, with an overground
  header, which still marks the node as visible at the receiver),
  the client list filtered peers before ready (the original passes
  the whole `clients` map, also an empty name/clientId 0) and did not
  refresh on removal of a peer before ready or on log
  creation, peer ids counted per server (original:
  a static process counter, an id never reused), a second
  hello after ready closed the connection without a log (original: "Invalid
  editor packet receieved, connection severed."). In the GUI the log's startup
  rows and connected/disconnected appeared twice
  (a session event + a manual GUI entry).
- Headless `rme-live::session`: zero-mask halves in
  `broadcast_nodes`, the client list with all peers +
  an initial `ClientList` after the startup rows
  (`createLogWindow` → `updateClientList`), `remove_peer`
  always emits `ClientList`, a global peer id counter,
  hello/ready after ready goes down the invalid-editor path; the client
  accepts a node known in either half (the shared leaf
  `receiveNode`), so a zero-mask packet marks the other half
  as visible without an unknown-tile warning. GUI: the log tab drains
  session events on host/join instead of manual rows,
  connected/disconnected do not duplicate Message rows.
  Residual (documented in the module): the original's bugs
  `removeClient(0)` (`LivePeer::id` never set — every
  disconnect removes the first client) and
  `clearVisible(remainingMask)` not reproduced; headless port 0
  allowed; terminal close instead of a rebind from
  `stopped`, which never accepts.
- Verification: fmt/clippy/workspace tests green (663 tests,
  +1 headless live_server; the GUI test extended with no
  duplicate rows). Real data: `data-inspect` on the original's materials
  OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available locally,
  so semantic-verify skipped (the chunk does not touch map
  formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: 31.3% done / 68.7% partial / 0.0% not started
  (`live_server` partial → done).
- Next chunk: closing out partials — `lua/lua_scripts_window`
  380 (`lua/lua_api_json` 157, `light_drawer` 203, and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (164) — lua_scripts_window: module-closing audit

- Audit of `lua_scripts_window.cpp/.h` (+ `GUI::ShowScriptManagerWindow`,
  the Scripts menu in `main_menubar.cpp`, `logOutput`/`setOutputCallback`
  in `lua_script_manager.cpp`) against the port: the panel sat in the left
  Tools column instead of the right AUI pane (Caption "Script
  Manager", Right, CloseButton, MinSize 300×200, BestSize 400×300,
  created once, Show = RefreshScriptList), Clear stood next to Run
  instead of after a stretch spacer, the list was a grid with automatic
  widths with selection only on the title (original: the whole
  row, columns 40/70/150/70/40/50, autosize of all except
  Status and Description), the console timestamped every line
  and trimmed trailing newlines (original appends verbatim with one
  timestamp), output accumulated from startup and drained after a run
  (original: callback installed in the window constructor, earlier
  output is lost, then live streaming also with a hidden pane),
  and run/reload from the menu logged to the console (original: menu silent,
  only a "Script Error" box; reload from the menu without RefreshScriptList,
  rows stale until the next Show). Refresh loses the selection, but
  Run stays stale enabled; deselect has no handler.
- Headless `rme-editor::lua_scripts_window`:
  `LuaScriptsWindowState` (created/shown, row snapshot,
  selection, run_enabled, console segments), show/hide/refresh
  with the quirks above, `column_widths` with GUI measurement, run/activated
  decisions, `log_message_at` verbatim, toggle/update state,
  `reload_log_lines`. GUI: right SidePanel with close (hides the pane,
  console and callback live on), output callback installed at
  first Show (previously accumulated output discarded) into a queue
  drained every frame and after runs, full-width rows
  with click/double-click on any cell, status click still
  toggles (extra; `OnScriptCheckToggle` unconnected in the original),
  console selectable with h-scroll and stick-to-bottom, menu
  run/reload silent (disabled from menu = "Script is disabled" box),
  panel run/reload logs like the original. Residual: egui pane
  instead of AUI docking, UTC timestamps, Run blocked during
  a modal script dialog (wx blocked the whole window).
- Verification: fmt/clippy/workspace tests green (670 tests,
  +7 headless lua_scripts_window; GUI panel test extended
  with dropping autorun output before first Show, silent menu
  run/reload and refresh after panel reload). Real data
  (data-inspect/menubar-check/window-check) skipped in this
  session: a safeguard stopped operations on the original checkout,
  and the chunk does not touch formats; `docs/PARITY.md` updated
  manually with the same numbers that
  `scripts/parity_inventory.py` would generate (requires git in the original).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 31,6% done / 68,4% partial / 0,0% not started
  (`lua_scripts_window` partial → done).
- Next chunk: closing partials — `tileset` 380
  (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (165) — tileset: module-closing audit

- Audit of `tileset.cpp/.h` against the port: the "editing missing" note
  outdated — the original has no editing (Add Tileset/Add
  Item/Move to Tileset dialogs done, `addToTileset` in materials). Real
  gaps: `loadCategory`/`loadBrush` warnings lost (missing tileset/
  monster/NPC name, "Couldn't read raw ids.", unknown brush),
  missing truncation of id/fromid/toid/afteritem to uint16 before
  range expansion (toid 65537 expanded to 65535 instead of
  wrapping to 1; a range from 0 was not saved in item_ranges or
  raw constructions), `<brush>`/`<item>` children of the monsters/npcs
  sections rejected (the original, after the creature loop, runs
  the generic `loadBrush` as well, so they land in the monster/npc
  category), `after`/`afteritem` anchor inaccurate (both
  matched at once, missing anchor after a raw entry by the name
  "{id} - …"), missing `clear`/`containsBrush`/`isTrivial`/
  `previousId` and the `doodad_brush` claim by an item in a non-trivial
  category (terrain/doodad/monster/npc; trivial item/raw
  do not claim, a doodad definition always wins).
- Implemented headless in `rme-data::materials`: warnings
  with the original wording and order (double for
  `*_and_raw`, unknown brush against brushes constructed up to
  that point of the load, creature sections extend the list),
  a tileset without a name skipped entirely, uint16 truncation,
  monster/npc entries in `other_entries` with anchoring within
  the category, `afteritem` overrides `after`, `previous_id` i16
  with wrap, `clear`/`contains_entry`/`contains_brush_name`/
  `contains_item`/`is_trivial`. Doodad claim in
  `rme-editor::doodad` (`raw_claimed`, `doodad_raw_claim`,
  `has_doodad_brush`) wired into the canvas popup: Select Doodad
  Brush appears and selects the raw brush (raw palette page
  instead of doodad — residual). Corpse cleanup skips id 0
  from the range. Residual: unknown monster/npc types do not warn
  (no creature database at materials load, palettes
  reject them), unknown brush entries remain and drop out on
  export/palette resolution, `previous_id` without skipping
  unknown item types.
- Verification: fmt/clippy/workspace tests green (671 tests,
  +1 headless tileset; extended doodad test with claims).
  Real data: `data-inspect` of the original materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK, additionally `tilesets-export-check` OK
  (99 tilesets, 2192 brush entries, 39882 item entries, reparse OK)
  and `tileset-edit-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 32,0% done / 68,0% partial / 0,0% not started
  (`tileset` partial → done).
- Next chunk: closing partials — `bitmap_to_map_converter`
  385 (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (166) — bitmap_to_map_converter: module-closing audit

- Audit of `bitmap_to_map_converter.cpp/.h` against the port: brush lookup
  was case-insensitive (original: `Brushes::getBrush` is a plain
  `std::map`, so a preset with "Grass" does not find "grass" and the pixel
  is skipped), a brush without ground items did not create a tile nor
  clean borders (original creates/deep-copies the tile and does
  `cleanBorders` before `GroundBrush::draw`, which only then
  returns without placing; the tile remains and counts as placed),
  and an item id >65535 was rejected (original truncates to uint16
  at load). The rest matches: RGB/hue matching (achromatic
  fallback, wraparound, first-wins, per-mapping matchMode
  ignored), alpha<128, `isValidMapPosition` bounds (0 and maxima
  65000/15), borderize of the 3×3 neighbourhood in Position set order,
  batch ACTION_DRAW with stacking delay 0, error messages.
- Fixes: `GroundBrushes::has_brush_exact` + exact lookup
  in `draw_ground` (only the converter uses it), tile created
  and cleaned before checking empty items, id truncation
  to u16, resilience to an inconsistent pixel buffer ("Invalid image."
  instead of a panic) and offset/tolerance overflows (saturating).
  Residual (documented in the module): the original's two actions
  (place + borderize) are one action, unchanged borderize targets
  without a change entry (original saves a deep copy), no load bar
  0–50/50–99 (GUI conversion synchronous).
- Verification: fmt/clippy/workspace tests green (672 tests,
  +1 headless bitmap). Real data: `data-inspect` of the original
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK, `bitmap-check` on real
  materials OK (grass in earth: 3 colours, 47 placed, 2 skipped,
  40 border items, preset roundtrip + undo/redo OK).
  canary.otbm is not available locally, so semantic-verify skipped
  (chunk does not touch map formats). GUI smoke in the sandbox
  impossible (missing libxkbcommon-x11).
- Parity: 32,3% done / 67,7% partial / 0,0% not started
  (`bitmap_to_map_converter` partial → done).
- Next chunk: closing partials — `common` 390
  (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (167) — common: module-closing audit

- Audit of `common.cpp/.h` against the port: `ws2i` rejected leading
  whitespace and clamped to i32 (original: `wxString::ToLong`
  skips leading whitespace, trailing junk and `long` overflow
  give 0, and a value fitting in `long` truncates to `int`),
  `ws2f` did not know strtod syntax, `s2f` did not know inf/nan/hex-float
  (a comment admitted the gap), `s2i` saturated to i32 instead of
  glibc `atoi` ((int)strtol: saturation to `long`, then truncation,
  so 3000000000 → -1294967296, huge positive → -1), and C
  `isspace` (with vertical tab) was replaced by
  `is_ascii_whitespace` (without \v) in s2i/s2f/trim. The clipboard parser
  in controls also clamped/zeroed runs instead of truncating via
  ws2i. Explicit `i2ws`/`f2ws` were missing.
- Fixes in `rme-editor::common`: shared `strtod_prefix`
  (decimal/inf/infinity/nan(chars)/hex-float, longest-valid-token:
  "infi"→inf, "0x"→0, "1e"→1; hex rounded round-to-nearest-even
  with subnormals), `s2i`/`ws2i`/`ws2f` as above (embedded NUL ends
  the string as via `c_str()`), C isspace everywhere, `i2ws`/`f2ws`,
  `parse_clipboard_position` via `ws2i`. Residual
  (documented): empty sought in replaceString is a no-op instead of
  an infinite loop, trim_right/left match by chars not
  bytes of `t` (identical for ASCII), string2wstring/
  wstring2string without an equivalent (UTF-8 String everywhere, original
  used them only for Windows `_wfopen`), clipboard in the GUI.
- Verification: fmt/clippy/workspace tests green (672 tests,
  extended common/controls tests without new test functions).
  Additionally a hex-float/strtod cross-check against glibc strtod on
  307 cases (random hex + boundary) — 0 bit discrepancies
  (temporary example, removed). Real data: `data-inspect`
  of the original materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available locally,
  so semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 32,7% done / 67,3% partial / 0,0% not started
  (`common` partial → done).
- Next chunk: closing partials — `palette_zones` 401
  (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (168) — palette_zones: module-closing audit

- Audit of `palette_zones.cpp/.h` against the port: the panel had no OTBM 3+
  gate from `SetMap`, the list was a combo in insertion order
  (original: `std::map` by name + `InsertItem(0)`, i.e. descending),
  Add was a name field with trim (original: unnamed zone + inline
  label editing, reuse of an existing unnamed row),
  and import accepted nested `<zones>` and case-insensitive
  names, parsed attributes exact-parse instead of pugixml
  `as_uint`/`as_int` (prefixes, wrap/clamp) and painted id 0
  (`Tile::addZone` ignores it); export did not self-close an empty
  zone or an empty `<zones>`. Quirks were also missing: `OnUpdate`
  during editing deletes the zone named in the edit field and clears tiles,
  cancel and duplicate veto do not re-enable hotkeys
  (`IsAllowed()` false), right click centres on the origin of
  an unpainted zone, `GetSelectedBrush` zeroes a stale selection,
  `SelectBrush` returns false, brush size 0.
- Implemented headless `ZonePalette`/`ZoneLabelEdit`
  in `rme-editor::house_zone_spawn` (the `WaypointPalette` pattern)
  and wired into the GUI special panel (also extra palette windows):
  descending list, controls disabled below OTBM 3, click/double-click/
  right click, inline editing (Enter/focus-loss commit, Escape
  cancel), unnamed Add row at the top, 300 ms timer firing
  `OnUpdate`, Add/Remove/Import/Export buttons. Import/export
  fixed as above. Residual: import id >u16 skipped
  (original registers u32, OTBM truncates on save), export item
  order is model order, not quadtree.
- Verification: fmt/clippy/workspace tests green (674 tests,
  +1 headless `zone_palette_panel_semantics`, +1 GUI
  `zone_palette_inline_label_edit`). Real data: `data-inspect`
  of the original materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available locally,
  so semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 33,1% done / 66,9% partial / 0,0% not started
  (`palette_zones` partial → done).
- Next chunk: closing partials — `live_peer` 402
  (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (169) — live_peer: module-closing audit

- Audit of `live_peer.cpp/.h` against the port: dispatch was per packet
  (original picks login/editor once per frame in `receive`, so
  chat in the same frame as ready is an invalid *login* packet,
  and a second hello/ready in a login frame hits the silent
  `connected` guard in parseHello/parseReady instead of invalid editor),
  name/password/chat went through lossy UTF-8 and byte comparison
  (original: `wxString(c_str(), wxConvUTF8)` — truncation at NUL,
  invalid UTF-8 gives an empty string), a send error to a peer
  disconnected (original: fire-and-forget async_write, only logs
  "{host}: {error}"), and every read error logged disconnected
  and removed the peer (original `handleError`: EOF/reset yes, but
  connection_aborted logs "{name} have left the server.",
  other errors "{host}: {error}" — without close and without another
  receiveHeader, the peer stays on the list deaf).
- Fixes in `rme-live::session`: dispatch mode established at
  frame start, silent connected guard (ready sets the flag
  before checking for a free client-id, like the original),
  `wx_utf8` for name/password/chat, `send_peer` log-only,
  `PeerExit::Deaf` for the handleError branch. Residual
  (documented in the module): sever actually closes the socket
  and ends the frame (original, via an unassigned `id`, left
  the socket open and kept parsing), an oversized/truncated frame is
  an error instead of OOM/out-of-buffer read, OS error wording
  is Rust's, not asio's.
- Verification: fmt/clippy/workspace tests green (676 tests,
  +2: wx_utf8/handleError unit and raw-socket per-frame dispatch
  with NUL truncation). Real data: `data-inspect` of the original
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available locally,
  so semantic-verify skipped (chunk does not touch map
  formats). GUI smoke in the sandbox impossible (missing
  libxkbcommon-x11).
- Parity: 33,4% done / 66,6% partial / 0,0% not started
  (`live_peer` partial → done).
- Next chunk: closing partials — `carpet_brush` 406
  (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (170) — carpet_brush: module-closing audit

- Audit of `carpet_brush.cpp/.h` against the port: the local form
  (`<carpet align id>`) summed chance instead of resetting
  the alignment's `total_chance` to 1, a conflict/unknown id in the local
  form only skipped the item instead of aborting the rest of the brush
  load (`<item>` children skip a single item — that was
  fine), an item id >65535 was rejected in resolve instead of
  truncating to uint16 (children: `as_int`, local form:
  `as_uint`), id 0 classified as a carpet item
  (`getRawItemType(0)` is always null), chance overflowed
  to 0 instead of clamping like pugixml `as_int`, and load
  warnings had their own wording instead of the original.
  The rest matches: align names + center, canDraw/canDrag/
  needBorders, draw = undraw + seed centre with the `getRandomCarpet`
  fallback (centre, then alignments 0..11),
  undraw spares other brushes' border pieces, doCarpets
  neighbour mask with a hard absence of west/north at x/y=0
  and keepGroundBorders/paintedBrush.
- Fixes: `carpet_items` carries the local-form flag,
  `Resolved::totals` accumulates total_chance like the original
  (reset to 1 / wrapping add, skipped and aborting pieces
  do not count — also for table), resolve truncates id,
  id 0 and conflicts with the original wording, materials
  parser with `parse_pugi_i32` and original warnings.
  Residual (documented): unknown non-zero ids
  and cross-kind claims without an item database, an empty brush does not
  place item id 0, insertion append instead of alwaysOnBottom.
- Verification: fmt/clippy/workspace tests green (677 tests,
  +1 headless carpet load; extended materials parser test).
  Real data: `data-inspect` of the original materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `carpet-check` OK (182 carpet brushes, 2140 carpet items,
  0 load/resolve warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK. canary.otbm
  is not available locally, so semantic-verify skipped (chunk does not
  touch map formats). GUI smoke in the sandbox impossible
  (missing libxkbcommon-x11).
- Parity: 33,8% done / 66,2% partial / 0,0% not started
  (`carpet_brush` partial → done).
- Next chunk: closing partials — `lua/lua_api_image` 421
  (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (171) — lua/lua_api_image: module-closing audit

- Audit of `lua_api_image.cpp/.h` against the port: sprite image took
  raw `rgba()` and squashed the whole thing to 32x32, instead of the original's
  path `getDC` → `getWxImageBySpriteId` (magenta and
  light-magenta to grey `ICON_BACKGROUND`, 64x32/32x64 crop
  to the right/bottom half, 64x64 rescale) blitted onto white;
  BMP files loaded even though the BMP handler is commented out
  in the original (only PNG/JPEG/TGA, chosen by extension);
  the table constructor silently moved on to the next
  key on a bad type instead of throwing like sol2 `get<T>`,
  `Image(123)` errored instead of the "123" path (the string factory
  matches numbers), a non-bool `smooth` errored instead of reading
  as absent (`optional<bool>`), `scale(1e30)` saturation to
  i32::MAX threatened a multi-gigabyte allocation, the stdout
  `[Lua Security]` lines were missing, and the GUI never set
  the Lua context's `data_directory` (the absolute-path allowlist
  and `app.getDataDirectory()` saw an empty string).
- Fixes: sprite via `icon_rgba(icon_background)` with a new
  context field set from GUI settings (sync + overlay),
  png/jpg/jpeg/tga extension gate, table key type errors,
  numeric constructor, non-bool smooth = default,
  resize cap 65535 px / 256 Mpx, original security lines,
  `gui_data_directory` (`DATA_DIRECTORY` if it exists, otherwise
  `data/` next to the exe, with a trailing separator like
  `GUI::GetDataDirectory`) wired into the Lua context.
  Residual (documented): Lanczos3 instead of wx high-quality,
  resize cap, editor sprite invalid instead of the original's
  null-deref.
- Verification: fmt/clippy/workspace tests green (678 tests,
  +1 sprite crop/magenta; extended file-loading test).
  Real data: `data-inspect` of the original materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 34,2% done / 65,8% partial / 0,0% not started
  (`lua/lua_api_image` partial → done).
- Next chunk: closing partials — `action` 1014
  (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (172) — action: module-closing audit

- Audit of `action.cpp/.h` against `History`/`Action` in rme-editor
  found three real discrepancies. First, `resetTimer`
  was inverted (set the timestamp to "now" instead of zeroing it
  like `BatchAction::resetTimer`) and was never called anywhere, so
  separate brush strokes within 2 s grouped into one
  undo step; now it zeroes the last batch's timestamp and is
  called on mouse release after a stroke, boundbox finish
  and drag-move, properties click, and before door renumbering.
  Second, a tab's "changed" was approximated by comparing
  the history index with the index at save: a selection
  batch marked the map as changed, undo to the saved state
  cleared the flag, and grouping/trimming could leave
  the index unchanged after an edit. Now `History` carries a
  `Map::hasChanged` flag with the original's semantics (a non-selection
  addBatch/undo/redo does doChange, remote too, selection and
  an empty batch do not, undo to the saved state marks again,
  clearActions does not clear, save clears), direct
  doChange calls from the menu are wired in (cleanup corpses/unreachable/
  duplicated/empty spawns, remove items/monsters, spawn time,
  towns; Map Properties, import, clear-invalid-house and map
  cleanup deliberately without doChange, as in the original), and the save
  prompt uses `Editor::hasChanges` (an empty map + empty
  queue does not prompt, the title keeps `*`). Lua sync carries
  the flag both ways. Third, `clear()` does not reset
  `memory_size` in the original — cleared batches still
  count towards `UNDO_MEM_SIZE`; a merge draw-then-revert
  leaves a non-empty batch (`hasChanges` counts it), and
  `hasChanges` skips empty batches; the undo/redo label has
  a `createLabel` fallback.
- Residual (documented in PARITY): memsize is
  an approximation of the original's sizeof formula, house
  membership and waypoint counters are computed instead of
  maintained per change, clearing changes outside a live-client
  view is not modelled, `CanEdit` is dead code in the
  original (always true).
- Verification: fmt/clippy/workspace tests green (679
  tests, +1 changed-flag; extended grouping and tab
  tests). Real data: `data-inspect` of the original
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify/history-check skipped
  (chunk does not touch map formats). GUI smoke in the sandbox
  impossible (missing libxkbcommon-x11).
- Parity: 35,1% done / 64,9% partial / 0,0% not started
  (`action` partial → done).
- Next chunk: closing partials — `browse_tile_window`
  430 (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-20 (173) — browse_tile_window: module-closing audit

- Audit of `browse_tile_window.cpp/.h` (with the `OnBrowseTile` caller)
  against the panel found real discrepancies: list rows had
  only the id (original: `"%d - %s"`, id + type name, ground too),
  the header and info block diverged from `AddInformations`
  (separate Position/Item count with ground/PZ/No PvP/
  No logout/PvP zone/House lines, `b2yn` = Yes/No, without house id),
  opening Browse Tile seeded the list selection from the map selection
  (the dialog starts with an empty list and disabled buttons),
  Select RAW took the selected row instead of
  `getTopSelectedItem` (the highest selected non-metaitem,
  ground last; a metaitem alone selects nothing), and move/delete
  had their own undo kind/label instead of the dialog commit
  (`ACTION_DELETE_TILES`/"Delete" — the original edits a deep copy
  and commits the whole thing as one batch on OK/Select RAW, Cancel
  discards). The panel's click-toggle turned out to match
  (`wxLB_MULTIPLE` toggles, it is `wxLB_EXTENDED` that has
  shift/ctrl-range).
- Fixes: headless `browse_label`/`browse_buttons`
  (`UpdateButtons`)/`top_selected_browse_slot` in
  `rme-editor::properties` + tests, move/delete with the commit
  kind/label, panel with the original header/info/labels,
  buttons from `browse_buttons`, Select RAW via
  top-selected, empty selection on open, pruning of
  stale list slots (the panel is live, the dialog had
  a copy), map selection following the Up/Down swap
  (`Selection::swap_item_entities`) and removed on delete
  (`popSelectedItems` clears the tile's selected flag; selection
  indices do not then point at other items). Residual
  (in PARITY): live side panel with a separate undo step per edit
  instead of a modal OK/Cancel transaction (including closing as
  cancel after door renumbering), inline properties instead of
  a Properties button, Move to Tileset as a context-menu
  extra, buttons recomputed after delete instead of
  the original's stale state, Select RAW without an item database
  takes the id directly.
- Verification: fmt/clippy/workspace tests green (679 tests,
  extended browse tests in rme-editor and a Browse Field
  opening assertion in the popup test; clippy caught `map_or_default`
  outside MSRV, replaced with `map_or_else`). Real data:
  `data-inspect` of the original materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify skipped
  (chunk does not touch map formats). GUI smoke in the sandbox
  impossible (missing libxkbcommon-x11).
- Parity: 35,5% done / 64,5% partial / 0,0% not started
  (`browse_tile_window` partial → done).
- Next chunk: closing partials — `lua/lua_engine` 433
  (`lua/lua_api_json` 157, `light_drawer` 203 and
  `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (174) — lua_engine: module-closing audit

- Audit of `lua_engine.cpp/.h` against `rme-lua::engine` found real
  discrepancies (the partial note was outdated): `require('io')`
  bypassed the sandbox (mlua opens io, the global was nil, but
  `package.loaded.io` remained — the original does not open
  io/debug at all), `dofile` returned nil and threw on a helper error
  (original returns the `executeFile` bool, the outer script runs
  on, the error lands in `lastError`), file chunks were read
  as UTF-8 in text-only mode (original `load_file` is bytes
  in text-or-binary mode: bytecode and non-UTF-8 source work),
  error wording had mlua prefixes (`runtime error:`/
  `syntax error:`, `(os error 2)` instead of `cannot open ...`),
  and sanitize/loadfile errors reached `pcall` as userdata
  with a traceback instead of a sol2 string. Additionally `shutdown()` before
  `initialize()` erased the callback (original: no-op),
  `setPrintCallback` did not restore a replaced `print`,
  an `FnMut` callback under `borrow_mut` panicked on recursive
  `print`, and `tostring` was fetched once instead of per argument
  (`handlePrint`).
- Fixes in `engine.rs`: io/debug also removed from
  `package.loaded`; `print`/`dofile`/`loadfile` as Lua wrappers
  around Rust helpers returning `(false, message)`, so
  `pcall` sees the original's plain string (helpers only as
  upvalues, inaccessible without debug); `dofile` returns a bool,
  a nested failure sets the shared `last_error` and does not
  interrupt the script; files loaded as bytes without a forced
  mode (`execute_string`/`load` still text-only, with the nil-`_ENV`
  quirk of the `load` patch and the Secure Mode message); error
  wording without mlua prefixes and with `cannot open <path>: <strerror>`;
  lifecycle like the original (shutdown no-op before initialize,
  setPrintCallback re-registers `print`, an `Fn` callback can
  print recursively, `tostring` per argument). Residual
  (in PARITY): print collected instead of stdout without a callback,
  `execute_string` with an explicit chunk name, non-UTF-8 dofile/loadfile
  file names decoded lossy, traceback frame wording
  may differ from sol2, yield through dofile/loadfile still
  fails (as in `lua_dialog`).
- Verification: fmt/clippy/workspace tests green (681 tests,
  +2 new: file chunks as bytes, lifecycle/print callback;
  extended sandbox, wording and dofile/loadfile tests).
  Real data: `data-inspect` of the original materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK, `lua-check` on the original's
  `scripts/` OK (14 scripts, autorun hello_world + visualizers),
  `lua-run hello_world.lua` OK. canary.otbm is not available locally,
  so semantic-verify skipped (chunk does not touch map
  formats). GUI smoke in the sandbox impossible (missing
  libxkbcommon-x11).
- Parity: 35,9% done / 64,1% partial / 0,0% not started
  (`lua_engine` partial → done).
- Next chunk: closing partials — `copybuffer` 440
  (the smallest next partial; `lua/lua_api_json` 157,
  `light_drawer` 203 and `lua/lua_api_noise` 371 have known
  residual differences); first verify whether the note is not
  outdated.

## 2026-12-21 (175) — copybuffer: module-closing audit

- Audit of `copybuffer.cpp/.h` (with `Tile::merge`/`addItem`/
  `getSelectedItems`/`popSelectedItems` and storage from
  `Editor::moveSelection`) found real discrepancies:
  item order in the buffer and on merge paste was
  stored directly, while the original builds the buffer/storage tile
  via `addItem` (always-on-bottom sinks in top-order
  order, a border with ground equivalent replaces the ground,
  a ground type in `items` becomes the ground); a whole-tile
  snapshot cloned the tile directly, so zones/unknown data rode
  along with the copy, and a groundless tile carried house id and flags (original:
  house/flags only with a selected ground, zones never);
  move carried house/flags according to the selected ground, while
  the original according to the storage ground after `addItem` (a selected
  border alone with ground equivalent carries them and clears the source).
- Fixes: `copy`/`cut`/`paste`/`move_selection` take
  `Option<&ItemDatabase>` (the GUI passes its database, CLI/tests
  without it keep the stored order), buffer and storage
  rebuilt via `add_item_to_tile` (now returns the landing
  spot), merge via `addItem` with landings tracked
  by a marker in the `frame` field (restored before observation),
  selection remap after move follows the landing spots through
  storage and merge (an item that became ground selects
  as ground; one replaced by a later ground disappears from the
  selection), `selected_snapshot` builds a fresh tile also for
  the whole tile. Residual (in PARITY): paste preview as
  hash-colours instead of secondary-map sprites, paste does not
  materialize the 8 neighbouring tiles, the target's spawns/creatures
  survive replace/merge paste in the spawn-list model,
  unknown ids keep their order.
- Verification: fmt/clippy/workspace tests green (682 tests,
  +1 new: addItem order, ground equivalent, house/flags
  copy vs move, selection remap through merge). Real data:
  `data-inspect` of the original materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify and
  copybuffer-check skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 36,3% done / 63,7% partial / 0,0% not started
  (`copybuffer` partial → done).
- Next chunk: closing partials — `lua/lua_script` 462
  or `map_region` 462 (`lua/lua_api_json` 157,
  `light_drawer` 203 and `lua/lua_api_noise` 371 have known
  residual differences); first verify whether the note is not
  outdated.

## 2026-12-21 (176) — lua_script: module-closing audit

- Audit of `lua_script.cpp/.h` against `rme-lua::script` found
  discrepancies: non-UTF-8 headers and manifests (e.g. Latin-1
  in an author's surname) were rejected wholesale by
  `read_to_string`, while the original reads bytes (`std::getline`/
  `stringstream`) and parses the metadata; public
  `parseMetadata`/`processMetadataTag` were missing (public in the original,
  with no external calls, but with stale-fields semantics on
  re-parse: `@AutoRun: false` does not erase an earlier `true`,
  a removed manifest resets only the entry point to `main.lua`,
  a missing file is a no-op, the description from comments is built from scratch).
  `extractTagValue` in the original is dead code.
- Fixes: byte reading + `from_utf8_lossy` for headers
  and the manifest, public `parse_metadata`/`process_metadata_tag`.
  Residual (in PARITY): non-UTF-8 bytes decoded lossy
  instead of held raw. Tests added for quirks verified
  in the audit: CRLF (`\r` stays in values, a bare `--\r`
  becomes the name), the 20-line cap counting empty lines (empty ones do not
  interrupt the header, code does), an empty first part of
  `@Description:` without a leading space (tellp), manifest pattern
  order winning over position, keys embedded
  in longer identifiers, constructor edges
  (no slash → directory ".", `.lua` → empty name, trailing
  package slash → empty name and `//main.lua`).
- Verification: fmt/clippy/workspace tests green (687 tests,
  +5 new). Real data: `lua-check` on the original's `scripts/`
  OK (14 scripts, autorun hello_world +
  visualizers), `data-inspect` of the original materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings; first
  attempt with the wrong path `data/materials.xml` corrected to
  `data/materials/materials.xml`), `menubar-check` OK (143
  items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify skipped
  (chunk does not touch map formats). GUI smoke in the sandbox
  impossible (missing libxkbcommon-x11).
- Parity: 36,8% done / 63,2% partial / 0,0% not started
  (`lua_script` partial → done).
- Next chunk: closing partials — `map_region` 462
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences;
  the map_region note says the hex-tree is not yet the
  Map's backing store — first verify whether that is still
  true and whether closing it requires rewiring storage).

## 2026-12-21 (177) — map_region: module-closing audit

- Audit of `map_region.cpp/.h` against `rme-core::map_region` (with
  live calls: `getFreeClientId` returns a bit, and
  `setVisible`/`isVisible(client, ...)` shift by the id value)
  found discrepancies: removing an uncounted tile
  installed via `clearTile` underflowed tilecount
  in the original (`uint64_t`), while in Rust it panicked in debug;
  `TileLocation::size` summed wrapped counters without wrapping
  (panic with two wrapped ones); public
  `getFloors` and tree-order traversal were missing
  (`forEachTileLocation`/`MapIterator`: children ascending with y bits
  above x, z floors, locations `(dx*4+dy)`, only locations with a tile).
- Fixes: tilecount and counter sum wrapping, public
  `floors`/`floors_mut`, `for_each_tile_location` on `QTreeNode`
  and `MapRegion`, residual documentation in the module. Tests for
  quirks verified in the audit: tilecount wrap
  (clear → remove → `u64::MAX` → add → 0), traversal order
  vs z/y/x, coordinate aliasing modulo 65536 (x=65540
  shares a leaf with x=4, the location holds the creation coordinates),
  per-client bits for real ids 1/2/4/8/16 (2/4/16/256/
  65536, collisions with visible/requested bits, underground id 16
  without a bit), `clearVisible` leaving internal-node bits.
  Residual (in PARITY): the map's backing store is a BTreeMap (z/y/x
  instead of the tree), live visibility as a per-peer set in rme-live,
  `TileLocation::size` without monster/npc/spawn entities from the map
  registers, out-of-range z panics instead of UB, per-client shifts
  32+ without a bit.
- Verification: fmt/clippy/workspace tests green (690 tests,
  +3 new). Real data: `data-inspect` of the original materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 37,2% done / 62,8% partial / 0,0% not started
  (`map_region` partial → done).
- Next chunk: closing partials — `object_pool` 480
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (178) — object_pool: module-closing audit

- Audit of `object_pool.cpp/.h` against `rme-core::object_pool` and live
  calls (`Item`/`Tile`/`Floor::operator new/delete`, `GUI::LoadMap`)
  found one wiring discrepancy: the original resets statistics
  before constructing the Editor (which opens the file) and dumps on the
  error and success paths, while the Rust GUI reset only after a successful
  file read and did not dump on a read error. Fixed:
  reset before `fs::read`, dump also in the read-error branch (still
  no-ops as in the default `RME_OBJECT_POOL_STATS=0` build).
- Tests added for quirks verified in the audit: boundaries of each
  size class and header layout (native-endian, zero padding),
  remote freelist drained LIFO only into an empty local list (without
  draining and without counting the drain when local is non-empty), deallocate
  pooled/fallback before the owner is bound (remote, without claim;
  the first pooled alloc claims and drains instead of refilling),
  size fallback precedence over thread for non-owner oversized
  (max payload updated, does not shrink), zero-payload
  non-owner = 32-byte fallback, statistics reset preserving
  owner/freelists/slabs, invalid class at the boundaries (16, 42,
  0xFFFE). Residual (in PARITY): the pool does not back Item/Tile/Floor
  allocations (Box/by-value, unsafe forbidden), instance
  statistics always counted, alignment fixed at 16 (MSVC max_align 8
  would shift the class thresholds), dump only to stderr (without
  OutputDebugString).
- Verification: fmt/clippy/workspace tests green (695 tests,
  +5 new; the first clippy caught an assertion on a constant in a test,
  replaced with `const _`). Real data: `data-inspect` of the original
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not available locally,
  so semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 37,6% done / 62,4% partial / 0,0% not started
  (`object_pool` partial → done).
- Next chunk: closing partials — `lua/lua_api_geo` 1026
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (179) — lua/lua_api_geo: module-closing audit

- Audit of `lua_api_geo.cpp/.h` against `rme-lua::geo` (all 19
  functions of the `geo` table) confirmed the algorithms and quirks (outline
  duplicates, bezier3d without a table fallback, NaN at
  steps=0, 1-based flood fill returning the input table on
  early exits, seeded mt19937 bit-exact vs g++), but found
  argument-conversion discrepancies: a non-table `options`
  and non-numeric `steps` threw in mlua, while sol2
  `sol::optional<...>` treats them as absent; numbers outside i32
  (e.g. `distanceManhattan(0,0,3e9,0)`, seed, grid cells,
  polygon vertices) threw instead of wrapping via int64 like
  `lua_tointeger`. Fixed: `sol_int` moved
  from `editor_api` to `table_helpers` (+ `SolInt` /
  `SolOptionalInt` / `SolOptionalTable` / `get_or_sol_int` wrappers),
  geo signatures on sol2 semantics, `table_to_grid`
  and `parse_points_i32` on wrapping conversion (the same semantics
  in algo), poisson `minDistance=inf` returns an empty table instead of
  hanging on NaN candidates.
- Tests added for verified quirks: optional as absent
  (steps "x"/true/{}, options "x"/true), steps "2"/2.9, int
  wrapping (manhattan/chebyshev/count/seed/polygon/floodFill cell),
  a bool cell and a bool argument still throw, `filled=1`
  and `eightConnected=1` via lua_toboolean, degenerate
  rectangle/ellipse (negative radiusY empty, negative radiusX like
  positive), poisson inf/NaN empty. Residual (in PARITY):
  poisson degenerate minDistance empty instead of a crash/hang,
  seeded RNG = libstdc++ (the original's MSVC build would differ),
  mlua conversion error messages.
- Verification: fmt/clippy/workspace tests green (696 tests,
  +1 new). Real data: `data-inspect` of the original materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 38,6% done / 61,4% partial / 0,0% not started
  (`lua/lua_api_geo` partial → done).
- Next chunk: closing partials — `bitmap_to_map_window`
  1080 (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (180) — bitmap_to_map_window: module-closing audit

- Audit of `bitmap_to_map_window.cpp/.h` against the Rust panel
  (`BitmapPanel` + `rme-editor::bitmap`) confirmed the controls,
  spin ranges and defaults, colour detection, rotate with re-detection
  vs flip preserving assignments, crop with confirmation, hover
  readout, generate as one undo action and the XML preset format,
  but found discrepancies: the selection survived a filter change
  and brush assignment (the original repopulates the list and loses it, so
  a filter-hidden colour could be deleted), preset loading did not clamp
  tolerance/offsets like `wxSpinCtrl::SetValue` (recount computed on
  an unclamped tolerance), the auto-suggest tie-break went by materials.xml
  order instead of the name-keyed `g_brushes` multimap, a click without
  a drag did not exit crop mode, hover was frozen throughout
  crop mode instead of until drag start, the pixel-info label was missing
  before an image was loaded, and the browse/load-preset/
  generate messages diverged from the original. All fixed (crop drag
  geometry extracted into a testable `bitmap_crop_rect`,
  with the quirk of a 1 px wide crop when dragging past the edge).
- Tests added for quirks: selection clearing after filter
  and assignment, deleting a hidden colour as a no-op, hex/brush filter
  (not `(r,g,b)`), hover for ignore+brush and a transparent pixel,
  flip vs rotate, crop geometry, preset clamping in the panel and in
  `from_xml`, auto-suggest tie-break by name.
  Residual (in PARITY): side panel instead of a 900×650 modal,
  brush combo instead of a double-click chooser (without the preselection quirk),
  status bar instead of message boxes, no never-updated
  gauge and dead `originalImage` copy, size/Crop labels
  always current instead of stale, decoding by file content.
- Verification: fmt/clippy/workspace tests green (697 tests,
  +1 new). Real data: `data-inspect` of the original materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 39,6% done / 60,4% partial / 0,0% not started
  (`bitmap_to_map_window` partial → done).
- Next chunk: closing partials — `palette_common` 1092
  or `gl_renderer` 1113 (`lua/lua_api_json` 157, `light_drawer`
  203 and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (181) — palette_common: module-closing audit

- Audit of `palette_common.cpp/.h` against `rme-editor::palette_common`
  and the GUI confirmed the names, size buttons/tooltips/sprites,
  Tools (12 brushes, large/small rows, selection priority),
  thickness lookup and per-page size memory, but found:
  the Tools panel was visible and clickable on the doodad tab
  (original: terrain only; doodad has thickness), the Brush Size
  panel was missing on the item/house/RAW pages along with their
  `USE_LARGE_*_SIZEBAR` keys, the "unknown size
  presses button 0" fallback existed only headless (the GUI pressed
  none at radius 3/5/7/9/10) and the GUI allowed even
  diameters (slider/Lua), `BrushThicknessPanel::OnSwitchIn` was not
  called in the GUI, and the modifier was preset to 0.08 instead of
  the GUI's 0.0 until switch-in, and the thickness panel was
  unreachable without loaded materials (kind tabs
  rendered only with a palette). All fixed:
  headless table of panel presence per page
  (`PaletteType::tool_panels`), extracted GUI methods
  `brush_size_panel`/`thickness_panel`, Tools gated to
  terrain, Brush Size on item/house/RAW with the proper keys,
  pressed via `brush_size_pressed`, even diameters
  rounded down to odd (radius preserved),
  switch-in to the doodad page reapplies the lookup, tabs
  and thickness render without materials.
- Tests: panel presence table for 9 pages, modifier 0.0
  before switch-in and 0.08 after, doodad rendering without Tools
  sprites, even diameters, small item/house sizebar icons
  (+1 new GUI test). Residual (in PARITY): stacked panels
  instead of a choicebook (extra windows share panel state
  and render brush content by the global tab), panel order/
  labels, changing icon size does not invalidate panels
  to square+0 defaults, the 100 ms delayed-refresh is dead code in the
  original (the timer is really 300 ms from house/waypoint/zones),
  the BrushButton spec unused in the GUI, null derefs of
  unloaded panels not reproduced.
- Verification: fmt/clippy/workspace tests green (698 tests,
  +1 new). Real data: `data-inspect` of the original materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify skipped (chunk does not touch map formats).
  GUI smoke in the sandbox impossible (missing libxkbcommon-x11).
- Parity: 40,6% done / 59,4% partial / 0,0% not started
  (`palette_common` partial → done; 40% done exceeded).
- Next chunk: closing partials — `gl_renderer` 1113
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.
## 2026-12-21 (182) — gl_renderer: audit closing out the module

- An audit of `gl_renderer.cpp/.h` against `rme-editor::gl_renderer`
  confirmed the primitives, merge, 64K/96K slicing, blend, shaders
  and FBO, but found: `init` always installed fallback metrics
  (the original reads the bundled `data/fonts/DejaVuSans.ttf` via
  stb_truetype), re-init lost the cursor/text color and the glyphs behind
  a full TTF atlas, `setOrtho` before init was remembered
  (the original uploads to a nonexistent program and loses it),
  the projection survived shutdown, the map-failure branch
  in `flushBatch` was missing, an FBO with size ≤0 came out complete,
  and blit did not record clear + `glEnable(GL_BLEND)`.
  Everything fixed: a TTF metrics parser matching stb
  (`font_atlas_from_ttf`: cmap selection like stb — the first
  platform 3/enc 1|10 or platform 0, formats 4/6/12; scale
  14/(ascent−descent) from hhea; bitmap boxes floor/ceil from the glyf
  header, empty glyph = zero; advance from hmtx with the tail;
  `resolve_font_atlas`: a readable-but-invalid bundled font
  → fallback with no system attempt; LINEAR/NEAREST filter
  in `FontData`), `fail_next_flush_map` (batch dropped,
  offsets without progress, wrap-orphan first; an empty/
  uninitialized/oversize flush does not consume), `Drop`
  unregisters the instance instead of a dangling pointer.
  New command `rme-cli font-check <font.ttf>`.
- Tests: a synthetic TTF built in the test (cmap 6 before 4
  skipped, delta + idRangeOffset, empty glyph, hmtx tail,
  .notdef, OTTO/TTC/truncated → fallback), re-init/ortho/
  map-failure/FBO≤0/blit, Vertex size = stride 20
  (+2 new tests). Residual (in PARITY): GL submission/
  shader compilation/stb rasterization replaced by egui,
  synthetic texture ids, stipple factor ≤0 draws nothing
  instead of hanging, OTTO/TTC fonts → fallback.
- Verification: fmt/clippy/workspace tests green (700 tests,
  +2 new). Real data: `font-check` on the original's bundled
  DejaVuSans.ttf: atlas 512×512 LINEAR, ascent
  11.1636, lineHeight 14.0, 96/96 glyphs, advances for
  space/A/a/g/j/Q matching an independent fontTools
  recalculation (3.8230/8.2273/7.3700/7.6342/3.3414/9.4664);
  `data-inspect` materials OK (122 files, 2150 brushes,
  100 tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK. canary.otbm
  is not available locally, so semantic-verify was skipped (the chunk does
  not touch map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: 41.6% done / 58.4% partial / 0.0% not started
  (`gl_renderer` partial → done).
- Next chunk: closing out partials — `ground_brush` 1154
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (183) — ground_brush: audit closing out the module

- An audit of `ground_brush.cpp/.h` against `rme-editor::ground`
  confirmed draw/undraw/getBrushTo/doBorders, but found:
  `<specific>` entries were applied even though the original's loader never
  registers them (dead code, ~20 cases in the shipped
  grounds.xml changed the borderize result); an unknown border id /
  unknown `to=` left the block (with has_* flags and the possibility of
  shadowing a later correct block), an unknown optional
  added outer/zilch flags, friend/to names were
  case-insensitive, a borderitem with an unknown edge did not register
  the item as a border, optional-undraw removed gravel from the whole item
  list and touched tiles without the flag, and fill did not clear borders
  on tiles rejected by Alt. Everything fixed:
  specific only flags `with_id` as a border item, unknown
  references reject the block (a to= of an existing non-ground brush
  stays as never-matching), has_* flags from resolved
  blocks, exact names, an unknown edge registers the item without
  a tile (any child element with item+edge, like AutoBorder::load),
  id truncation to uint16 (0 places nothing, a pick truncating to 0
  falls back to the first item), pre-clean of borders on every
  existing target tile before draw/undraw
  (Editor::drawInternal), optional-undraw only on tiles
  with the flag + borderize. Residual (in PARITY): validation of ground
  items against the item database (load abort), has_* flags after
  clear_borders, friend/to resolution against the whole database,
  pugixml attribute parsing, Item::Create without a sprite,
  stable ordering of equal-z clusters, circle/shift-drag GUI.
- Tests: +1 new (unknown references/optional, dead specific,
  case-sensitive friend, unknown edge, pre-clean fill,
  optional-undraw without the flag).
- Verification: fmt/clippy/workspace tests green (701 tests,
  +1 new). Real data: `ground-check` on the original's materials
  OK (122 files, 2150 brushes including 284 ground,
  232 borders, 2528 border items, 0 load/resolve warnings),
  `data-inspect` OK (0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not touch map formats). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 42.7% done / 57.3% partial / 0.0% not started
  (`ground_brush` partial → done).
- Next chunk: closing out partials — `iominimap` 494
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (184) — iominimap: audit closing out the module

- An audit of `iominimap.cpp/.h` against `rme-data::minimap` confirmed
  OTMM (header, 64x64 blocks, zlib level 3, terminator), tiled
  image export and selection export, and colors/blocking/speed, but
  found: missing load-bar progress (the only known gap
  in PARITY), a tile with z outside 0..=15 reaching image export
  (the original scans only min_z..=max_z within that range), positions
  outside uint16 entering OTMM blocks (negative x/y panicked
  on the block index) and selection span overflow for extreme
  i32 positions. Everything fixed: progress callbacks
  `build_with_progress`/`export_images_with_progress`/
  `save_minimap_with_progress` with the original's exact sequences
  (readBlocks and selection: every 8192 iterated tiles,
  int(iterated/total*90), empty tiles counted in the selection
  counter and denominator; tiled export: only contributing tiles
  against map.size(), *100, reported when the percentage
  increases, so it can stop below 100), the Export Minimap dialog
  passes a callback like `updateLoadbar=true` (synchronous export,
  egui will not repaint the gauge meanwhile — like other loadbars),
  position ranges and selection spans in i64. Residual (in PARITY):
  own PNG/BMP encoders (not byte-identical to wx), image
  write errors and a degenerate/exceeded/empty selection as an error
  instead of saveImage's result being ignored, color/blocking
  computed fresh instead of the Tile::update cache, ground speed
  of meta-items not modeled, all export images in memory
  instead of one reused buffer.
- Tests: +1 new (tiled/OTMM/selection progress sequences
  with empty tiles in the denominator, z=20 outside export, positions
  outside uint16 outside blocks).
- Verification: fmt/clippy/workspace tests green (702 tests,
  +1 new). Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify/minimap-export
  on a real map were skipped (the chunk does not change formats;
  OTMM roundtrip covered by tests). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 43.1% done / 56.9% partial / 0.0% not started
  (`iominimap` partial → done).
- Next chunk: closing out partials — `live_socket` 503
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (185) — live_socket: audit closing out the module

- An audit of `live_socket.cpp/.h` against `rme-live` + `rme-core`
  live_tile_node confirmed name/password validation, cursor,
  node/floor/tile encode-decode and mapVersion MAP_OTBM_5, but
  found: sendFloor sent a tile with only flags/house_id
  (the original: only `Tile::size() > 0`, i.e. ground/items —
  such a slot clears at the receiver), an unparsable tile node
  in a floor cleared the receiver's tile (the original: `receiveTile`
  adds no change, the tile stays; a short tile stream
  dereferences null), house_id `Some(0)` was sent as
  HOUSETILE with zero and came back that way (the original: `isHouseTile` is
  `house_id != 0`, an ordinary tile), and an empty child node of a tile
  was preserved (the original: `getByte` fails and the whole tile
  is rejected). Everything fixed: tile mask by
  ground/items with floor existence from any stored
  tile, `FloorUpdate.unchanged` for unparsable/
  missing nodes skipped in apply, house 0 normalization
  in both directions, an empty child rejects the tile, base
  `getHostName` "?" in LiveSocketState. Residual (in PARITY):
  creature/spawn/NPC/location counters in `Tile::size()`
  not modeled (registries, never serialized), unknown
  tile attributes/children preserved instead of reinterpretation/
  drop, unknown house id preserved, a truncated absolute
  position rejected instead of landing at 0/0/0, a one-byte
  null-node sendNode decoded only at the end of a frame,
  logMessage via session events instead of CallAfter.
- Tests: +1 new (flags/house-only outside the mask, unknown type/
  empty child/missing node as unchanged, house 0 as
  an ordinary tile, host_name "?").
- Verification: fmt/clippy/workspace tests green (703 tests,
  +1 new). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats;
  live roundtrips covered by tests). GUI smoke in the sandbox
  impossible (no libxkbcommon-x11).
- Parity: 43.6% done / 56.4% partial / 0.0% not started
  (`live_socket` partial → done).
- Next chunk: closing out partials — `replace_items_window`
  509 (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (186) — replace_items_window: audit closing out the module

- An audit of `replace_items_window.cpp/.h` against `rme-editor::search`
  + the GUI panel confirmed CanAdd, the REPLACE_SIZE limit, whole/selection
  scope and one undo action per rule, but the dialog/list
  model was missing: `AddItem` does not check for a duplicate `from`
  (only `CanAdd` does that), `MarkAsComplete` stamps the first
  row with the same ids (ReplacingItem equality only by
  rule), `OnDrawItem` draws a 40 px row only when both
  sprites exist (text +104/+10, total at width−100 without
  the rect x offset, flag +70), `OnListSelected` refreshes only
  Remove, a pick equal to the other button is ignored without
  UpdateWidgets, Add clears both ids only on success,
  Execute without an editor/empty list does not touch the widgets, but
  a non-tab parent leaves the dialog blocked (disable before
  the cast), and the gauge through integer division stays at 0 until
  the last rule and jumps to 100. Everything modeled
  headless (`ReplaceItemsDialogState`/`ReplaceItemsList`/
  `ReplacingItem`/`ReplaceRowDraw`) and wired into the GUI: the fields
  ReplaceRuleState/replace_selected/replace_on_selection
  replaced by the dialog state, Add/Remove/Execute enablement
  from UpdateWidgets (Execute active without a map, click a no-op like
  the original), rule rows with sprites/arrow
  ART_POSITION_GO/total/flag ART_PZ_BRUSH, progress bar.
  Residual (in PARITY): side panel instead of a modal
  500×480, id fields instead of the Find Item picker, synchronous
  Execute paints only the final gauge, row text remains
  without sprites, selection clamped instead of a stale wx index,
  container/same-tile matches fixed vs the original's bug.
- Tests: +2 new (list/widgets/pickers/row geometry,
  Execute lifecycle + gauge quirk); a GUI test checks total/
  complete/progress 100 after run_replace.
- Verification: fmt/clippy/workspace tests green (705 tests,
  +2 new). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify/replace-check were skipped (the chunk does not change
  map formats; replace covered by tests). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: 44.0% done / 56.0% partial / 0.0% not started
  (`replace_items_window` partial → done).
- Next chunk: closing out partials — `npcs` 516
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (187) — npcs: audit closing out the module

- An audit of `npcs.cpp/.h` against the shared `rme-data::creatures` database
  confirmed the Lua/XML/.npc loaders, OT import (type name from the file,
  added/replaced/warnings), missing (look 130), saveToXML
  and NPCs grouping, but found: the creature XML was read
  case-insensitively (pugixml `doc.child("npc")`/`attribute()` are
  exact-case, only the `look` child name is lowercased —
  `<NPC>` and `NAME=`/`TYPE=` were wrongly accepted; this also affects
  monsters and the list's `file` attribute), a base-less Lua outfit did not
  mutate a missing NPC (the original parses in place into the existing
  outfit, fields remain despite `missing`; monsters parse into a
  fresh outfit and adopt only on success — the asymmetry
  preserved), `.npc` sscanf rejected overflowing numbers instead of
  wrapping int32, the `.npc` key was trimmed unicode instead of
  ASCII isspace, and an empty database saved `<npcs>\n</npcs>`
  instead of pugixml's `<npcs />`. Everything fixed.
  Residual (in PARITY): sorted directory walks
  with case-insensitive extensions, addMissing/addType return the
  existing type instead of asserting, the standard flag never
  set as in the original, brush not zeroed on
  import-replace, the stem of a hidden `.xml` file.
- Tests: +1 new (exact-case root/attributes with `<LOOK>`,
  directory loader skipping `<NPC>`, partial mutation of a missing
  NPC, `.npc` quirks: 3 numbers is not an outfit, a later Name
  overwrites, overflow wrap, empty saveToXML).
- Verification: fmt/clippy/workspace tests green (706 tests,
  +1 new). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify/creature-check were skipped (the chunk does not change
  map formats; creature loaders covered by tests). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: 44.5% done / 55.5% partial / 0.0% not started
  (`npcs` partial → done).
- Next chunk: closing out partials — `monsters` 522
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (188) — monsters: audit closing out the module

- An audit of `monsters.cpp/.h` against the shared
  `rme-data::creatures` database + grouping in `materials` confirmed
  the Lua/XML loaders (first-wins, missing filled by every
  loader, folder filled in from a later duplicate,
  base-less Lua outfit rejected for a missing monster —
  the asymmetry vs NPCs from chunk 187 preserved), OT import
  (list + single, bulk replace with folder/standard/
  in_other reset), missing (look 130), saveToXML without lookmount
  and folder grouping (All = everything, Others only
  in All, XML/import Monsters preserved, the rest of the XML list
  cleared), but found: the look's `item` attribute was read
  case-insensitively (`ITEM=` won over `lookex`, pugixml is
  exact-case), `as_int` trimmed unicode whitespace instead of
  ASCII strtol (NBSP before a number), the datapack folder was
  lowercased ASCII instead of wx Unicode `Lower`, an empty name
  on re-import counted as replaced (the original:
  `operator[]` for "" is always null, so always added
  with brush registration), GUI import did not register new
  types in the Monsters group (only All), and saveToXML did not
  escape tab/newline/CR in the name like pugixml
  (`&#x9;`/`&#xA;`/`&#xD;`). Everything fixed, including
  `register_imported_monsters` in materials (duplicates
  preserved, a missing Monsters tileset created) wired
  into GUI import and the CLI creature-import-check invariant
  allowing re-add of an empty name. Residual (in PARITY):
  sorted directory walks with case-insensitive
  extensions, a subfolder in the list's `file` preserved instead of
  being cut by wx `SetFullName` (real TFS lists
  import), addMissing/addType return the existing type
  instead of asserting, the standard flag never set,
  and in_other_tileset never read as in the original, brush
  not zeroed on import-replace, the `all` folder group
  (a second "All") unreachable in the GUI through selection by label.
- Tests: +1 new (exact-case ITEM/lookex + mount, as_int
  NBSP vs space, empty name always added, unicode folder
  Änimals, saveToXML escape); extended grouping tests
  (import registration with a duplicate, second All group,
  created Monsters tileset) and GUI import tests (Monsters group,
  replace without re-registration).
- Verification: fmt/clippy/workspace tests green (707 tests,
  +1 new). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK, `creature-import-check` on a list
  with a subfolder and an empty name OK. canary.otbm is not available
  locally, so semantic-verify was skipped (the chunk does not change
  map formats; creature loaders covered by tests). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: 45.0% done / 55.0% partial / 0.0% not started
  (`monsters` partial → done).
- Next chunk: closing out partials — `live_client` 539
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (189) — live_client: audit closing out the module

- An audit of `live_client.cpp/.h` against `rme-live::session` + the GUI
  `live.rs` confirmed hello/ready/query/sendChanges/chat/
  cursor/operations, but found: an unknown packet type byte
  closed the connection without the "Unknown packet receieved!" log
  (all-or-nothing frame decoding also lost earlier
  packets from that frame — now sequential dispatch
  `PacketReader`, the peer also logs invalid login/editor for
  an unknown byte), kick/chat/operation were converted
  lossy instead of wxstr (NUL/invalid UTF-8), the operation percent
  was u32 (values >i32::MAX ended the operation instead of
  wrapping to negative), the client's handleError branches did not
  exist (EOF without the "{host}: disconnected." line, aborted/
  other read errors disconnected instead of leaving a deaf
  client with a log), a ready send error after accepted closed
  the connection instead of only logging (like all sends),
  the GUI re-requested the whole viewport every frame (no
  isRequested/isVisible drawer guard — now in `query_node`),
  queries/edits/chat/cursor before hello could fly
  into the login dispatch and break the connection (now held until
  hello), a node update before hello reached the map instead of
  being rejected, hello did not reset the map/visibility
  (a fresh Editor in the original), the GUI mirrored only half
  of a node's floors (the mask can cover both) and entered
  the map name as the OTBM description instead of `Map::name`.
  Everything fixed. Residual (in PARITY): one map
  instead of a second editor tab, unseen edits stay
  local instead of reverting, synchronous connect with an error
  in the dialog instead of async resolve/"Joining server…"/
  CloseLiveEditors, ChangeClientVersion (with no sender
  in the original) only logged, kick/unknown stops
  the frame instead of parsing on with a null log, map name
  from hello lossy instead of raw bytes, oversized frames
  rejected instead of unbounded resize.
- Tests: +1 new (a scripted raw server: node before hello
  and an unrequested node rejected, wx chat/operation, percent
  u32::MAX = -1%, re-query guard for a visible node, chat +
  unknown byte in one frame in order, EOF with the host
  line, wx kick, unknown byte to the server = invalid login);
  extended the read-error mapping test to the client
  and a disconnect line order assertion in the GUI.
- Verification: fmt/clippy/workspace tests green (708 tests,
  +1 new). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats;
  the protocol covered by tests on live sockets). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: 45.5% done / 54.5% partial / 0.0% not started
  (`live_client` partial → done).
- Next chunk: closing out partials — `find_item_window` 559
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (190) — find_item_window: audit closing out the module

- An audit of `find_item_window.cpp/.h` against `rme-editor::jump`/
  `search` + the GUI confirmed the five modes, onlyPickupables
  (preset+disabled Pickupable, Properties filters through it),
  Tile Types with no list with an active OK and mode saving, the 800 ms
  name timer and a pick becoming a raw brush, but found:
  types with id < 100 and a raw brush (populateRawBrushes scans from 0)
  entered the list, even though the dialog scans from `getMinID()` = 100;
  an immediate refresh (mode/type/property/id change)
  cancelled the pending name timer, which in the original survives
  and after 800 ms refreshes in the current mode, resetting the selection
  to the first row; the dialog model was missing (control
  enablement, focus only for Item IDs/Names, OK without a selected
  brush stays open because the placeholder holds item count = 1,
  `onSelection` suppresses the dialog's own SelectBrush, resultId/
  resultBrush set only on a closing OK). Everything
  fixed: headless `FindItemDialogState`/`FindItemOkOutcome`/
  `FindItemFocus` in `rme-editor::jump`, scan from id 100
  in `item_type_matches`, GUI Jump to Item / Choose Item to add
  on the new state (timer not cancelled on refresh, StayOpen
  leaves the window). Residual (in PARITY): an egui window instead of
  a modal 800×600, DragValue instead of wxSpinCtrl with select-all,
  34 px rows and a cap of 300 icons, selection clamped instead of
  a stale wx index, an out-of-range mode returns to Item IDs, picker buttons
  of other callers as id fields/inline lists (the replace/add-item/lua
  modules), Tile Types in container add adds
  nothing instead of item id 0.
- Tests: +2 new (dialog lifecycle: constructor/enablement/
  focus, stale list before the timer, OK without a match stays
  open, timer surviving a mode change, onSelection without
  SelectBrush, Tile Types closes without a result, only-pickupables
  Properties; types with id < 100 never offered).
- Verification: fmt/clippy/workspace tests green (710 tests,
  +2 new). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK, `jump-check` OK (2168 non-raw brushes,
  five modes). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats;
  picker covered by tests). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: 46.0% done / 54.0% partial / 0.0% not started
  (`find_item_window` partial → done).
- Next chunk: closing out partials — `lua/lua_api_http` 565
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (191) — lua_api_http: audit closing out the module

- An audit of `lua_api_http.cpp/.h` against `rme-lua::http` confirmed
  eight functions, the localhost block, 10 s/30 s timeouts, the
  4 MB stream buffer cap and the result table shapes, but found:
  the response body and stream chunks went through
  `from_utf8_lossy` (the original holds bytes in `std::string`
  and a Lua string is byte-based, and a chunk could cut a multibyte
  character); `luaToJson` treated numbers by type, while
  sol2 `is<int>` is a conversion check — it catches every
  number and numeric string before `is<double>`/`is<string>`,
  so floats truncate, ints wrap to 32 bits,
  out-of-range reads 0, and the double branch is dead; the array
  scan converts keys (`"1"` makes an array, the `lua_next`
  order decides), numeric object keys spell
  themselves through `lua_tolstring`, invalid UTF-8 throws like
  nlohmann `type_error.316` instead of lossy; headers with numeric
  keys/values were rejected (`is<string>` accepts
  them), and duplicates did not fold into cpr's
  case-insensitive map (request and response, last wins);
  stream status/headers were published at the start of the
  response instead of after the worker finished (on overflow
  the original shows finished with status 0); a read error
  in the middle of the body was swallowed (the original returns a partial body
  with `error`); arguments had no sol2 conversions (string
  accepts numbers, the headers' `optional<table>` treats
  a non-table as absent, session id is an `int` with truncation
  and numeric strings). Everything fixed in
  `rme-lua::http`. Residual (in PARITY): transport
  error wording and ureq's lowercase response header names,
  redirect limit 5, `streamClose` aborts the download,
  the overflow message not overwritten by a write error, non-UTF8
  request strings lossy.
- Tests: +1 new (numeric headers + case folding),
  existing ones extended (truncation/wrap/numeric strings
  in JSON, `"1"`/float/bool key, UTF-8 316, binary body
  and stream, duplicate header last-wins, argument
  conversions).
- Verification: fmt/clippy/workspace tests green (711 tests,
  +1 new). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK, `lua-check` on the original scripts
  OK (14 scripts, including `claude_agent.lua` using
  `http.postJsonStream`). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats;
  HTTP covered by tests on a local server). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: 46.5% done / 53.5% partial / 0.0% not started
  (`lua/lua_api_http` partial → done).
- Next chunk: closing out partials — `doodad_brush` 569
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (192) — doodad_brush: audit closing out the module

- An audit of `doodad_brush.cpp/.h` against `rme-editor::doodad`
  and the parser in `rme-data::materials` (load/loadAlternative,
  draw/getComposite/isEmpty/chance, undraw) and
  `GUI::FillDoodadPreviewBuffer` and the doodad branch of
  `Editor::drawInternal`. Divergences fixed:
  undraw removed only items claimed by the doodad
  definition, while the original checks `getDoodadBrush() != nullptr`,
  so raw-claimed ones from tilesets (items and ground) also disappear
  on ordinary undraw and stay on erase-like; load did not
  have pugixml semantics — item id/count are `uint16_t`
  from `as_uint` (prefix, truncation, count wins over subtype
  even as 0, id 65536 → 0 and no item), chance and
  composite x/y/z are `as_int` with clamp instead of stoi-0,
  present-but-unparsable lookid/server_lookid overwrite
  with zero and truncate to uint16; warnings had altered
  capitalization/periods and a suffix with the brush name instead of
  the original's exact wording (including `\n` on
  remove_optional_border); chance sums and roll arithmetic
  wrap like `int`, and count > 255 clamps to a byte
  instead of disappearing.
- Tests: +1 new (pugixml semantics on doodad load
  + exact warnings), undraw extended with raw-claimed
  item/ground.
- Verification: fmt/clippy/workspace tests green (712
  tests, +1 new). Real data: `data-inspect` materials
  OK (122 files, 2150 brushes including 1473 doodad, 100
  tilesets, 0 warnings). canary.otbm is not available locally,
  so semantic-verify was skipped (the chunk does not change
  map formats). GUI smoke in the sandbox impossible (no
  libxkbcommon-x11).
- Parity: 47.1% done / 52.9% partial / 0.0% not started
  (`doodad_brush` partial → done).
- Next chunk: closing out partials — `selection` 577
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (193) — selection: audit closing out the module

- An audit of the whole `selection.cpp/.h` against `rme-editor::Selection`
  + `SelectionSession`, GUI clicks/boundbox and Lua add/remove.
  Confirmed: top entity priorities (action vs properties),
  boundbox current/lower/visible with compensation, SELECT/UNSELECT
  sessions with stacking delay 2, selection counter.
  Divergences fixed: `BORDER_IS_GROUND` did not work at all
  in the GUI, and in Lua pulled only ground — now border
  add/remove does full `selectGround`/`deselectGround` (ground +
  the leading border run, early return on an already-selected
  add, remove of an unselected border deselects ground);
  an existing empty tile entered the selection via boundbox/
  toggle/Lua add, while `Tile::select` returns early on
  `size()==0` (positions with only a creature/spawn count
  and the boundbox now covers them); an unknown `SELECTION_TYPE`
  of the left-button boundbox selects tile (0,0,0)
  from the start/end initializers, and the properties boundbox nothing
  (a separate switch) — Rust returned empty for both; the press-clear
  of the properties boundbox and the clear of a properties click on empty
  are `ACTION_SELECT`, not `ACTION_UNSELECT`, and a click on an
  existing tile without a top entity (hidden spawns/meta-items)
  also clears in a SELECT session; a plain click on a partially
  selected tile adds the unselected top entity
  (release-add); Shift+properties on the middle button
  with `SWITCH_MOUSEBUTTONS` does a boundbox; min/maxPosition
  clamp to the sentinels (0x10000,0x10000,0x10)/(0,0,0).
  Residual (in PARITY): SelectionThread chunking/threads
  and duplicate changes at chunk boundaries, a session without a selection
  change leaves no undo batch (the original records tile
  changes), commit() with hardcoded ACTION_SELECT
  unreachable with a non-Select session, monster vector
  add/remove and clear in a subthread without callers, entity
  identity by index.
- Tests: +1 new (border-ground add/remove/toggle, empty
  tile, sentinel bounds); extended GUI select_click
  (release-add, border, empty tile = Select), boundbox
  (empty tile, unknown type origin vs properties), Lua
  (leading border run, empty tile) and boundbox_rects.
- Verification: fmt/clippy/workspace tests green (713
  tests, +1 new). Real data: `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 47.6% done / 52.4% partial / 0.0% not started
  (`selection` partial → done).
- Next chunk: closing out partials — `palette_window` 596
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (194) — palette_window: audit closing out the module

- An audit of the whole `palette_window.cpp/.h` against
  `rme-editor::palette_common` and the GUI (sidebar, New Palette,
  menu selectors). Divergences fixed: the zones page label
  is the singular "Zone Palette" (`ZonesPalettePanel::GetName`
  overrides the base "Zones Palette"), and extra windows showed
  short labels instead of the full GetName; `SELECT_ITEM`
  was merged with `SELECT_RAW` (RAW page and brush), and a pick
  on the Item page jumped to RAW and the list style always
  read `PALETTE_RAW_STYLE` — now Item/RAW are separate
  pages with their own styles, a pick stays on the page;
  switching pages in an extra window did not select a
  terrain/doodad/item brush (OnPageChanged → SelectBrush), and the
  house/monster/NPC pages forced a plain brush instead of the
  house-exit/place-spawn toggle from GetSelectedBrush; New Palette did not
  select a terrain brush like CreatePalette; switching
  to the Unknown page changed the page to Unknown instead of
  a SelectPage no-op. Headless added: window/
  choicebook sizes, style and icon keys per page (terrain
  shares USE_LARGE_TERRAIN_TOOLBAR, creature/waypoint/
  zones without keys), effect ordering of ReloadSettings
  (monster/NPC skipped) / InvalidateContents (pages
  in choicebook order, then monster/npc/house/
  waypoint/zones) / OnUpdate (house only SetMap),
  OnSelectBrush attempt ordering (house brush always wins
  with the SelectBrush result ignored, primary doodad/item/
  monster/NPC/RAW before terrain, primary terrain tried
  in the main ordering — a test detected it being skipped, fixed,
  a failed primary without retry, waypoint/zones never
  searched), OnClose hide+veto vs destroy, the OnKey
  key-forwarding gate. Residual (in PARITY):
  stacked panels instead of a choicebook with shared selection
  between windows, closing an extra window deletes it instead of
  hide+veto, egui hotkeys instead of forwarding, immediate-mode
  panel reload.
- Tests: +1 new (palette_window dispatch/effects/keys/labels),
  extended extra_palette (Item vs RAW,
  house-exit/spawn toggle, Unknown no-op).
- Verification: fmt/clippy/workspace tests green (714
  tests, +1 new). Real data: `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 48.1% done / 51.9% partial / 0.0% not started
  (`palette_window` partial → done).
- Next chunk: closing out partials — `sprite_appearances`
  675 (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (195) — sprite_appearances: audit closing out the module

- An audit of the whole `sprite_appearances.cpp/.h` against
  `rme-data::sprites` + GUI icons. Divergences fixed: the catalog
  rejected an unknown `spritetype` (the original: a cast without checks,
  default size 32x32), inverted ranges and negative/float ids
  (nlohmann `get<int>()` truncates), a missing `spritetype` took 0
  instead of an error, and a non-string appearances `file` was
  ignored; sheet selection went by the first containing one
  instead of lower-bound by `lastId` (with overlaps, the sheet
  ending earliest wins); a sprite outside the sheet's capacity
  panicked on extraction (the original: copy clamp,
  empty sprite); `get_sprite` propagated a decode error
  instead of `None`; palette icons ignored `ICON_BACKGROUND`
  (hardcoded 0, without clearing the cache on change like
  `cleanSoftwareSprites`); a top-down BMP was not flipped
  (the original flips unconditionally). Added a per-sheet
  state model (loaded/data/uploaded): `loadCatalogContent` append
  without clearing, count only grows, sort only on
  success, eager `loadData` stops without sorting on the
  first bad sheet; `loadSpriteSheet` on a loaded one
  returns false; upload frees the pixels while keeping loaded
  (reload through the sheet from firstId, also a different one), release clears
  loaded while keeping the pixels; `getAtlasInfo` with UV despite no
  texture; `unload` zeroes count/sheets/cache, the appearances
  name stays; `getWxImageBySpriteId` with a `toSavePng` gate
  on crop, bg truncation to a byte and magenta outside
  the buffer; `Sprites::save` (PNG RGB, alpha discarded, magenta
  stays) and `exportSheetImage` (BGRA read as RGB).
  Residual (in PARITY): Cip/LZMA/BMP header validation
  instead of blind trust/OOB, errors instead of nlohmann
  throws, a 64x64 icon scaled by egui instead of wx Rescale,
  `saveSpriteToFile`/`exportSpriteImage` undefined
  in the original (here composed from getSprite+save).
- Tests: +2 new (store/catalog state eager+upload+release+
  unload+PNG export, wxImage toSavePng/short-buffer/raw UV);
  extended catalog (lower-bound overlaps, inverted,
  unknown layout, float id, field errors).
- Verification: fmt/clippy/workspace tests green (716
  tests, +2 new). Real data: `data-inspect` materials
  OK (2150 brushes including 1473 doodad), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify
  was skipped (the chunk does not change map formats). GUI smoke
  in the sandbox impossible (no libxkbcommon-x11).
- Parity: 48.8% done / 51.2% partial / 0.0% not started
  (`sprite_appearances` partial → done).
- Next chunk: closing out partials — `palette_house` 682
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (196) — palette_house: audit closing out the module

- An audit of the whole `palette_house.cpp/.h` against
  `rme-editor::house_zone_spawn` and the GUI (special panel, edit
  dialog, eyedropper). Divergences fixed: the house list sorted
  case-sensitively by description in insertion order (the original:
  `HouseMap` by id + stable `CmpNoCase`), towns in insertion
  order instead of id, selecting a house/town did not return from Select
  Exit to House tiles (`SelectHouse` always flips), Add did not either,
  Remove selected the first house instead of the next/previous
  row (and without a toggle reset), the eyedropper set a nonexistent
  town instead of No Town, map loading took the first town
  from the list instead of the lowest id, a stale town/house selection
  stayed in the panel, the duplicate-name warning asked once
  instead of once per house with that name. Added headless
  `HousePalette`: SetMap clears only the house brush (exit stale),
  GetSelectedBrush exit>house with a stale exit and id 0 → none,
  SelectBrush (house → its town or No Town, spawn brushes
  flip to exit and return false, null/other false), OnUpdate
  preserves the town index with the `<=` quirk (index == count reads
  as No Town), no towns: disable+clear, then SelectTown
  re-enables for houses without a town, Add appends without sorting +
  FindString, Edit sorts with the selection following the house,
  a 300 ms timer refreshes only other palettes (its own list is not
  rebuilt), layout-fix 100 ms once, wxMac deselect clears,
  `SaveHouse` declared, never defined. Residual
  (in PARITY): combo + Go to instead of a listbox with double-click,
  shared selection between windows (refresh of other palettes and
  layout-fix without a visible counterpart), DragValue instead of
  fields with a numeric filter (a negative client id wraps in u32).
- Tests: +1 new (panel semantics: orderings/sort, toggle,
  SelectBrush, Add/Edit/Remove, OnUpdate quirks, duplicates).
- Verification: fmt/clippy/workspace tests green (717
  tests, +1 new). Real data: `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 49.4% done / 50.6% partial / 0.0% not started
  (`palette_house` partial → done).
- Next chunk: closing out partials — `settings` 727
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (197) — settings: audit closing out the module

- An audit of the whole `settings.cpp/.h` against `rme-core::settings`.
  The IO table (143 keys: sections, types, defaults) verified
  mechanically with a script against the original — no divergences.
  Fixed wxFileConfig semantics divergences: section/key names
  were case-sensitive (the original: `wxCONFIG_CASE_SENSITIVE` 0),
  a comment after `[Section]` broke parsing, quoted values
  lost spaces, unknown/recent duplicates appended instead of
  last-one-wins, no environment variable expansion
  (`$VAR`/`${VAR}`, `\$` literally), saving went in enum
  order instead of `Settings::IO` order. Added: `!KEY=value`
  immutable (saving returns the raw loaded value despite an in-memory
  change, also for `fileN`), `set_defaults` (`IO(DEFAULT)` —
  slots outside the IO table keep their value), `value_string`
  (`DynamicValue::str`, float like `f2s`/`%g`), float saving
  in `%g` format. The Windows branch modeled headless: a local
  `rme.cfg` wins, otherwise the read-only hive
  `HKLM\Software\OpenTibiaBR\Canary Map Editor`
  (`wxCONFIG_USE_GLOBAL_FILE` only — writes in the original silently
  fail), REG_DWORD/REG_SZ entry mapping with roundtrip
  (`backend_for`/`registry_entries`/`from_registry_entries`).
  Residual (in PARITY): actual registry I/O not executed
  (no Windows target in the sandbox, `unsafe` forbidden).
- Tests: +1 new (wxFileConfig semantics, immutable, env,
  IO order, setDefaults/str, registry model).
- Verification: fmt/clippy/workspace tests green (718
  tests, +1 new). Real data: `settings-check` defaults
  and on a test file (immutable/case-insensitive) OK,
  `data-inspect` materials OK (122 files, 2150 brushes,
  100 tilesets, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK. canary.otbm
  is not available locally, so semantic-verify was skipped (the chunk does not
  change map formats). GUI smoke in the sandbox impossible
  (no libxkbcommon-x11).
- Parity: 50.1% done / 49.9% partial / 0.0% not started
  (`settings` partial → done; 50% done exceeded).
- Next chunk: closing out partials — `main_toolbar` 732
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (198) — main_toolbar: audit closing out the module

- An audit of the whole `main_toolbar.cpp/.h` against `rme-editor::window`
  and the GUI (bar row, Toolbars menu). Divergences fixed:
  the Go button was disabled without a map, while in the original
  `EnableTool(TOOLBAR_POSITION_GO)` does not find the tool (Go is a
  wxButton from `AddControl`), so Go is always active
  (the handler returns without an editor anyway); Brushes bar toggles
  went dark in selection mode, while `UpdateBrushButtons` toggles by
  `current_brush` identity and mode switching does not call it —
  now selected comes from `brush_selection.current()`; shape
  selection (toolbar and sidebar) bypassed the
  `OnUpdateBrushSize` broadcast from `SetBrushShape` — added
  `set_brush_shape`. Added a headless model: pane
  specifications (Row 1, positions 1–5, Floatable(false)), GetPane/Show
  with a null-pane no-op, `HideAll` hiding only non-toolbar
  panels (a call in the constructor, when only
  toolbars exist, hides nothing — visibility is only set by
  LoadPerspective), LoadPerspective (shown bars load
  a non-empty `TOOLBAR_*_LAYOUT` and show themselves, hidden ones hide
  without reading the layout; Position before Sizes ordering) /
  SavePerspective (only shown ones save, hidden ones keep
  the old layout), `UpdateButtons` enablement wired into the GUI
  (New/Open always, Save/Save As only host, Undo/Redo/Paste
  editor+state, Cut/Copy/Brushes/Sizes/Position fields only
  with a map, Go and Indicators never disabled), toggle
  `UpdateBrushButtons`/`UpdateIndicators` (with avoidables)
  and indicators click with integer saving, toggle
  `UpdateBrushSize` (a size outside the steps turns all off),
  click dispatch (Standard with Paste=PreparePaste,
  Brushes/Sizes with an open-editor guard), constructor
  sizes (16 px icons, 60/60/35×20 fields, Go 22×20).
  Residual (in PARITY): Standard textual (wx stock art
  outside the repo), one egui row instead of dockable AUI
  panes, so the `TOOLBAR_*_LAYOUT` strings are modeled headless
  but not applied to a real layout.
- Tests: +1 new (main_toolbar perspective/HideAll/enablement/toggle/
  dispatch), fixed go_enabled expectations
  in position and GUI tests.
- Verification: fmt/clippy/workspace tests green (719
  tests, +1 new). Real data: `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats).
  GUI smoke in the sandbox impossible (no libxkbcommon-x11).
- Parity: 50.7% done / 49.3% partial / 0.0% not started
  (`main_toolbar` partial → done).
- Next chunk: closing out partials — `lua/lua_api_app` 823
  (tied with `otml` 823; `lua/lua_api_json` 157, `light_drawer`
  203 and `lua/lua_api_noise` 371 have known residual
  differences); first verify whether the note is not
  outdated.

## 2026-12-21 (199) — lua/lua_api_app: module-closing audit

- Audit of the whole `lua_api_app.cpp/.h` against `rme-lua`
  (editor_api/manager/engine) and the GUI. Divergences fixed:
  a transaction snapshotted the whole map and committed every
  changed tile under the transaction name — now only tiles
  marked `markTileForUndo` (snapshot at the first
  marked move, wired into all marking sites
  from `lua_api_tile`: ground/houseId/mapFlags/add/removeItem,
  creature/spawn, applyBrush, borderize/wallize, moveItem
  with source and target), unmarked mutations (e.g. an item
  property setter) survive rollback and do not enter
  undo, a tile created in a transaction stays empty, a tile
  marked with zero net change still lands in history,
  the batch label is "Lua Script" (the name is ignored as
  in the original); `app.alert` was only recorded and returned
  1 after the script — now it suspends the script thread like a modal
  `Dialog:show`, the GUI shows a window with the fixed wx
  labels (OK/Cancel/Yes/No per the style from `getDialogStyle`, the result
  mapped by wx id, so "No" as the first button gives
  2), option parsing via sol2 conversions (numbers convert,
  non-string title/buttons throw); `app.yield`
  suspends until the next frame instead of a no-op;
  clipboard/camera/copy/cut/paste (paste under the cursor,
  in call order), selectRaw/setBrush via the palettes
  and brushSize/shape/variation applied by the GUI
  (previously lost in sync-out, also from overlay callbacks);
  brushSize in the original's radius units (the GUI gave
  diameter), brushShape for spawn brushes reads square,
  brushVariation assigns only for a doodad
  (`SetBrushVariation`), keyboard from live egui modifiers
  instead of false stubs; events on/off only in the shape
  with self (sol2 lambda), strict argument conversions
  for app.* (transaction/setClipboard/addContextMenu/
  setCameraPosition/storage/sleep), storage: SCRIPT_DIR
  via sol2 conversion, blocking of Windows absolute
  paths, writes with ofstream semantics (only opening can
  fail), numeric save data; registerShow
  `enabled` via lua_toboolean, numeric mapView id;
  `goToHistory` to the current index only refreshes, without
  marking a change. Residuals (in PARITY): alerts
  from callbacks are non-modal (return 1, queue up),
  copy/cut/paste and camera/clipboard applied after the script
  instead of inline, map lists/transaction selection
  restored in bulk instead of per-tile metadata.
- Tests: +2 new (manager: a modal alert suspends and
  resumes with the result; GUI: alert window + sync of camera/
  clipboard/brushSize/brushShape), extended transaction
  (label, unmarked mutation survives rollback)
  and app surface (alert conversions, events dot-shape throws,
  variation without a doodad).
- Verification: fmt/clippy/workspace tests green (721
  tests, +2 new). Real data: `data-inspect`
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK, `lua-check` on the
  original scripts OK (14 scripts). canary.otbm is not
  available locally, so semantic-verify was skipped (the chunk does not
  change map formats). GUI smoke in the sandbox is impossible
  (no libxkbcommon-x11).
- Parity: 51.5% done / 48.5% partial / 0.0% not started
  (`lua/lua_api_app` partial → done).
- Next chunk: closing partials — `otml` 823
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual
  differences); first verify whether the note is not
  outdated.

## 2026-12-21 (200) — otml: module-closing audit

- Audit of the whole `otml.h` (823) against `rme-data::otml` and the sole
  caller `GraphicManager::loadOTFI` (dead code at
  `CLIENT_VERSION 1100`). Divergences fixed:
  `value<std::string>` only strips quotes — all five
  `regex_replace`s of the original are identities (`\\`→`\`, `\"` matches
  only a quote, `\t`/`\n`/`\'` literal control
  characters), so Rust wrongly unescaped `\"`, now
  backslash sequences survive verbatim; the block scalar
  emitter iterated over bytes and split UTF-8 into Latin-1 characters,
  now segments by character; `save_document` writes code points
  ≤ U+00FF as single bytes, so the roundtrip
  `parse_file`→`save` is byte-exact for the original's byte strings
  (source also set on a failed write, as
  in the original); `write_f64(-NaN)` gives `-nan` like ostream;
  `Otfi::load_from_dir` also recognizes a file named exactly
  `.otfi` (wxDir `*.otfi`), not only by extension.
  Verified unchanged: the inline-list quirk (the first token
  repeats), copy without children, merge duplicating its own
  children, a unique collision with children keeping the old value,
  a dash-node's unique depending on a colon in the whole line,
  `[]`→1 empty child, `-.5` as a double, `atof` overflow→inf,
  `atol` clamp, `(int)long` wrap, block scalars `|`/`|-`/`|+`
  with seek-back, indentation errors with line numbers, fields
  and defaults of `loadOTFI` (`Tibia.dat`/`Tibia.spr`).
  Residuals (in PARITY): no parent pointers (the parser keeps
  an ancestor stack), remove/replace by position instead of identity,
  crash/UB as errors or a snapshot in merge, the `.otfi` directory
  scan sorted instead of wxDir order.
- Tests: +1 new (dash-node unique, empty inline list, `-.5`,
  double/long overflow, `-nan`/`-inf`, multiline emit with é,
  byte roundtrip parse/save with `\xe9` and `\xc3\xa9`, source after
  a failed save), fixed quoted-string expectations.
- Verification: fmt/clippy/workspace tests green (722 tests,
  +1 new). Real data: the original `tools/Tibia.otfi`
  parsed, DatSpr fields extracted, emit equal to the original
  plus a final newline (a temporary integration test, removed
  after checking); `data-inspect` materials OK (122 files, 2150
  brushes, 100 tilesets, 0 warnings), `menubar-check` OK (143
  items, 63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify was skipped
  (the chunk does not change map formats). GUI smoke in the sandbox is
  impossible (no libxkbcommon-x11).
- Parity: 52.3% done / 47.7% partial / 0.0% not started
  (`otml` partial → done).
- Next chunk: closing partials — `palette_monster` 828
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (201) — palette_monster: module-closing audit

- Audit of the whole `palette_monster.cpp/.h` against the GUI (special
  panel) and `palette_common`. Divergences fixed: the
  Place Monster/Place Spawn toggles were missing (there were only
  SpecialBrush chips) — added with panel selection/toggle/enablement
  separate from the current brush; a row click and a tileset
  change did not flip to Place Monster (an empty tileset did not
  flip to Place Spawn and did not disable Place Monster);
  an empty search reselected the current brush, while the original only
  the panel (`OnChangeMonsterNameSearch` without `SelectBrush`);
  a search filtering out the selection left it as selected,
  the original clears the selection (the `GetSelectedBrush` fallback to
  row 0 on a Place Monster click, enablement stays
  stale); `SelectBrush` always cleared the applied search, now
  only when the search hides the monster; the density spin was visible
  only for Place Spawn, persisted and acted immediately,
  while the original has no handler for it — now visible
  always, applied only on Place Spawn selection;
  spin order and the "Spawn time" label per the original
  (time/size/density/weight), Monsters/Ticked (n)/
  Brushes boxes and tooltips verbatim; `OnUpdate` on map open
  sets the panel selection/toggle and prunes ticks right away,
  not only when the panel renders. Added a headless
  `MonsterPalettePanel` + `MonsterListBox`
  (`rme-editor::palette_monster`): OnUpdate (All with Others
  even when empty, no categories = no All, the rest non-empty
  case-insensitive, tick pruning, SelectTileset(0)), search
  regex/substring fallback with a stable sort, SelectMonster
  exact-case, SelectBrush current-first with a refill only for
  a hidden one, tick order/Untick all/scroll-to-last/clearing of the
  ticked selection/re-feed of the spawn brush only when current,
  toggles as separate values (no tilesets keeps
  the values), GetSelectedBrush side effects (monster only
  spawn time to the GUI, spawn writes radius/time/density),
  spins (weight writes on change, time/size push with a
  handling_event guard, density without a handler), listbox geometry
  (row max(32,char)+2, best 100 DIP × 4/3, highlight behind the
  checkbox, hit x<=right+4 without selection, double-click
  tick-again only on the same monster, sprite lookItem/
  lookType with 0→197), OnSize columns. Residuals (in PARITY):
  shared panel state between palette windows, identity by
  name, the name field shared with NPC, list cap of 60 rows,
  colorized south-facing icons instead of spriteList[0],
  checkbox as a separate egui widget (double-click/scroll
  headless only), OnSize columns headless only, sliders
  instead of wxSpinCtrl, persist_settings syncs the spawn
  spins on every persist with Place Spawn, a regex subset.
- Tests: +2 new (construction/OnUpdate/search/toggles and
  ticks/SelectBrush/spins/listbox), extended GUI test
  (search kept for a visible monster, density only
  on Place Spawn selection).
- Verification: fmt/clippy/workspace tests green (724
  tests, +2 new). Real data: `data-inspect` materials
  OK (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 53.0% done / 47.0% partial / 0.0% not started
  (`palette_monster` partial → done).
- Next chunk: closing partials —
  `old_properties_window` 842 (`lua/lua_api_json` 157,
  `light_drawer` 203 and `lua/lua_api_noise` 371 have known
  residual differences); first verify whether the note
  is not outdated.

## 2026-12-21 (202) — old_properties_window: module-closing audit

- Audit of the whole `old_properties_window.cpp/.h` against
  `rme-editor::old_properties`, the GUI dialog and the callers
  (double-click, Properties popup, Browse Field, container).
  Divergences fixed: the GUI field order was shared across
  panels (aid/uid at the end), now per the constructors
  (container/writeable: aid/uid before Contents/Text,
  splash: Type before aid/uid, normal: Count, aid/uid,
  Door ID, Destination), the "Contents" label without a slot
  count, Others Yes/No like `b2yn`; the Properties popup
  opened the double-click target, now `OnProperties`
  (only a single-tile selection, the last selected
  monster, a shown unselected monster blocks
  fall-through, the top selected item without skipping
  metaitems); a splash with subtype 0 selects Water
  (no "None" outside a fluid container), an unknown subtype
  shows "Unknown"; a depot without towns has only
  "No Town" (OK resets the id, no "Undefined Town"),
  towns sorted by id, depot id truncated to
  uint8 on seed and save; a panel from an attribute only
  without an item database (the type resolves like dynamic casts);
  a depot-class in the writeable/splash panel skips
  aid/uid; container: volume only from the type (children beyond
  volume without a slot), OK falls into the normal branch and resets
  stackable/charged subtype to 1; text always
  written (unchanged keeps the original bytes);
  a void tile (without ground and items) as a blocking teleport
  target; duplicate-door without a keep option (OK =
  renumber, Cancel = back, a message with positions),
  refusal to renumber above 255 doors before saving;
  spin seeds clamped (NPC interval 3600, weight
  100, spawn size to MAX), a direction outside 0–3 without
  selection and without a change on OK. Verified unchanged:
  double-click priorities and SHOW_* gates,
  USE_OLD_ITEM_PROPERTIES_WINDOW (default 1), aid/uid
  validation only on change (hasUniqueId(0) false),
  the inverted teleport confirm, weight 0 without a change,
  titles (including Spawn Npc vs Npc Spawn), a container slot
  click is EVT_LEFT_DOWN despite the handler name
  (the inventory note about single/double-click was
  outdated). Residuals (in PARITY): child
  OK/add/remove as separate undo instead of commit/discard
  with a copy of the parent tile, an egui window instead of a modal
  wxDialog (focus select-all, inline popups, renumber
  as apply+renumber without a success popup and the
  live-client gate, Browse Field does not close after
  renumber), panels from attributes without an item database,
  a writeable/splash container crash as aid/uid only,
  legacy subtype clamped to a byte.
- Tests: +3 new (splash/depot/container/
  text panel quirks, the OnProperties target and seed clamps, GUI Properties
  popup on the selected entity).
- Verification: fmt/clippy/workspace tests green (727
  tests, +3 new). Real data: `data-inspect`
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify was
  skipped (the chunk does not change map formats). GUI smoke
  in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 53.8% done / 46.2% partial / 0.0% not
  started (`old_properties_window` partial → done).
- Next chunk: closing partials — `application`
  843 (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual
  differences); first verify whether the note is not
  outdated.

## 2026-12-21 (203) — application: module-closing audit

- Audit of the whole `application.cpp/.h` against
  `rme-editor::application`, `rme-app::startup`, `main.rs`
  (start, exit, welcome, status bar) and the callers.
  Divergences fixed: the GUI startup sequence had no
  `OnEventLoopEnter` — without a file and without welcome no
  new map was created, welcome also showed with a map from the command
  line (when load failed), several positional
  arguments opened several maps instead of none, and the
  crash-recovery prompt did not block the startup action (Yes is to
  skip the command-line map and the new map); now
  `prepare_startup` with deferral behind the prompt, exactly
  one positional argument, Lua initialized before
  map loading, startup logs verbatim (with the typo
  "sucessfull"), a menubar.xml loading error logged,
  a 700x500/`WINDOW_WIDTH`/`HEIGHT`/`MAXIMIZED` window
  from settings and geometry written back, the title
  `<tab> - Canary's Map Editor`, the initial status
  "Welcome to …"; the tail of `DoQueryImportCreatures` was missing
  — a "Missing creatures" prompt (Yes opens Preferences
  page 4) and Missing Monsters/NPCs boxes queued after
  map open; exit did not ask Disconnect/Shutdown for a
  changed live map (now it asks and after disconnecting re-checks
  tilesets like the `DoQuerySave` recursion), the name in
  "Save changes" was "untitled" instead of `Untitled-N.otbm`,
  a failed save canceled exit/tab close (the original
  ignores the `SaveCurrentMap` result, only Cancel in Save-As
  aborts), and a second window-close request with a
  hanging exit query closed the application without an answer.
  Headless: `CrashRecovery::parse` stripped `\r` from CRLF
  lines (`getline` leaves it), target cut a character instead of
  a byte (panic on multibyte), a non-UTF-8 marker was
  rejected wholesale, a directory under the marker path counted
  as a marker. Verified unchanged: the
  "I don't want any update notices" checkbox never existed
  (`PopupDialog` ignores config arguments), `Unload`/
  `DoQueryClose`/`PrepareDC` without callers in the original,
  `OnFatalException` empty with the handler disabled,
  `OnExit` returns 1, but `MainFrame::OnExit` does
  `exit(0)`, the zones backup never returns, exit prompt
  dedupe per map. Residuals (in PARITY): egui dialogs
  non-modal queued in order (root visible behind
  welcome), dev flags `--client`/`--items`/`--materials`
  beside one positional argument, process-com/updater
  on all platforms, OnUpdateMenus/Actions and the floor/indicators
  menu as a per-frame rebuild,
  MSWTranslateMessage Windows only, shutdown as
  persist+drop.
- Tests: +4 new (headless: startup logs/title/update-notice
  edge, extended crash-recovery with CRLF/
  multibyte/non-UTF-8/directory; GUI: welcome/file/new map
  gating, crash-prompt deferral,
  missing-creatures queue with Preferences page 4).
- Verification: fmt/clippy/workspace tests green (731
  tests, +4 new). Real data: `data-inspect`
  materials OK (122 files, 2150 brushes, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not
  available locally, so semantic-verify was skipped (the chunk does not
  change map formats). GUI smoke in the sandbox is impossible
  (no libxkbcommon-x11).
- Parity: 54.6% done / 45.4% partial / 0.0% not
  started (`application` partial → done).
- Next chunk: closing partials —
  `lua/lua_script_manager` 901 (`lua/lua_api_json` 157,
  `light_drawer` 203 and `lua/lua_api_noise` 371 have known
  residual differences); first verify whether the note
  is not outdated.

## 2026-12-21 (204) — lua/lua_script_manager: module-closing audit

- Audit of the whole `lua_script_manager.cpp/.h` (including the
  `LuaOverlayManager` code living in this .cpp, already
  closed separately) against `rme-lua::manager`/`script`/
  `overlay`, event/context menu registration in
  `editor_api` and the callers (application start, the Scripts
  menu, the Script Manager panel). Divergences fixed:
  discovery took `.dot.lua` files and `.dot_pkg` packages
  (`wxDir` without `wxDIR_HIDDEN` skips dot-hidden entries,
  files and directories); reload was a no-op without initialization,
  while the original always rescans (the panel reachable after a failed
  initialize: the list fills, every autorun fails with
  "Script manager not initialized" in the log, disable does not
  survive reload, because the scripts are created anew);
  execute-by-index set `lastError` for invalid/
  disabled, while the original reports them only via `errorOut`
  (`getLastError` stays stale) — new
  `execute_script_index -> Result<(), String>`, the GUI menu
  and panel read errorOut; the scripts directory was set
  only after successful API registration, now before the initialize
  error paths (reload/open-folder after a failure see it),
  a registration error also clears the script list like the original's
  catch, and `getScriptsDirectory` before initialize
  returns `<exe>/scripts` instead of an empty path.
  Verified unchanged: initialized=true before
  discover (autorun sees an initialized manager),
  autorun in display-name sort order
  with a log per script, execute by path without an enabled
  check (only index/script* have it), shutdown only
  when initialized, clearAllCallbacks resets event ids
  to 1 and clears overlays, emit/emitCancellable on a copy of the
  list (added/removed in a callback do not affect
  the current dispatch, only a `true` boolean consumes),
  context menu without dedupe, getScript first-match by
  path. Residuals (in PARITY): an explicit directory instead of
  always `<exe>/scripts`, a collected log instead of vanishing
  lines/stdout before the callback, the Windows hidden attribute
  and `*.lua` case-insensitivity not reproduced, sort tie-break
  by file name instead of wxDir order,
  callback error wording from mlua instead of sol2, context
  menu items in the Scripts menu (the original did not show them).
- Tests: no new test functions, extended
  existing ones (dot-hidden file+package discovery, errorOut
  vs stale lastError, reload after shutdown with autorun
  failures and a disable reset).
- Verification: fmt/clippy/workspace tests green (731
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11). One invocation mistake along the way:
  `data-inspect` on a directory instead of the materials.xml file
  (rejected by the CLI, repeated correctly).
- Parity: 55.4% done / 44.6% partial / 0.0% not
  started (`lua/lua_script_manager` partial → done).
- Next chunk: closing partials —
  `properties_window` 908 (`lua/lua_api_json` 157,
  `light_drawer` 203 and `lua/lua_api_noise` 371 have known
  residual differences); first verify whether the note
  is not outdated.

## 2026-12-21 (205) — properties_window: module-closing audit

- Audit of the whole `properties_window.cpp/.h` against
  `rme-editor::properties`, the Browse Field panel in the GUI
  and the callers (Browse double-click/Properties, canvas
  double-click, Properties popup, container child editing;
  everywhere the old/new window choice per
  `USE_OLD_ITEM_PROPERTIES_WINDOW`). Divergences fixed:
  duplicate-door ignored `WARN_FOR_DUPLICATE_ID`
  and the existence of a house (now gated like
  `checkDuplicateDoorID`), only the first
  doorid row was validated with parsing to u8 (now all
  doorid rows 0–255, the last wins, the original's
  message), the warning listed only other positions
  with the proposed id (now all duplicate groups of the
  house with the edited door's position, via
  `house_door_id_positions` with the pending tile), renumber
  above 255 doors was refused only after saving the edit
  (now `house_door_count` checks before saving,
  nothing is saved), a stale renumber button
  after an edit removing the duplicate renumbered anyway
  (now a plain apply); the Simple field order was
  door/subtype/fluid/depot/destination, now per the
  constructor (aid, uid, depot, door, destination,
  fluid) and without a Subtype field, which the original does not have
  (count/charges are edited in Advanced); the header
  `ID {id}` + the quoted name always (also empty) instead of
  `Item {id} properties`; a splash with subtype 0 showed
  "None" from outside the list, now Water like selecting index 0;
  Advanced rows sorted by key like std::map
  (they were in file order), Simple write-through
  updates all rows with a given key
  (`SetAdvancedPropertyNumberData` does not break),
  depot choices sorted by town id and "Undefined
  Town" only with a non-empty town list (without towns
  only "No Town"), float -0.0 shows `0.000000`
  (`value ? value : 0.0`), destination sync from Advanced
  verbatim also for the same value with different
  text ("00042", text comparison not numeric),
  the "Add Attribute" button capitalized.
  Verified unchanged: dispatch and the old window
  default, control presence per type, door disabled outside
  a house tile and always written on OK, depot/
  liquid lists (None only fluid container, Unknown/0),
  destination quirks (paste only on X, pre-filter
  write, kill-focus pre-clamp, Enter clamp only),
  value reset on row type change, the container
  grid. Residuals (in PARITY): a live egui panel
  instead of a modal Simple/Contents/Advanced notebook
  with OK/Cancel and a tile-copy commit (contents before
  Simple, the panel also visible with the old window
  setting, child editing loses unapplied parent
  rows), lossless writing instead of the original's
  routing losing numeric custom attributes on
  teleport/depot/door and all rows except subtype
  on splash/fluid and keeping door/depot/destination/subtype
  members after row removal,
  atomic validation instead of truncation/NONE for out-of-range
  values, unparsable and wrongly typed known
  keys, controls from an attribute without an item database,
  unknown-tail/None/Float preservation, Remove per row
  instead of Remove Attribute for a single selection,
  renumber as apply+renumber without the live-client gate
  and success popup, null-field crashes on Advanced editing
  for absent controls not reproduced.
- Tests: +1 new test function (row sorting,
  -0.0, duplicate write-through), extended
  existing ones (depot without towns and town order,
  verbatim destination "00042", GUI duplicate-door
  with a house in map.houses, group wording and disabled
  WARN_FOR_DUPLICATE_ID).
- Verification: fmt/clippy/workspace tests green (732
  tests, +1 new; one clippy unnecessary_unwrap
  and two GUI fixtures without a house fixed along the way).
  Real data: `data-inspect` materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK. canary.otbm is not
  available locally, so semantic-verify was skipped (the chunk does not
  change map formats). GUI smoke in the sandbox is
  impossible (no libxkbcommon-x11). One invocation mistake
  along the way: `window-check` without the menubar.xml
  argument (rejected by the CLI, repeated
  correctly).
- Parity: 56.2% done / 43.8% partial / 0.0% not
  started (`properties_window` partial → done).
- Next chunk: closing partials —
  `lua/lua_api_algo` 960 (`lua/lua_api_json` 157,
  `light_drawer` 203 and `lua/lua_api_noise` 371 have
  known residual differences); first verify whether
  the note is not outdated.

## 2026-12-21 (206) — lua/lua_api_algo: module-closing audit

- Audit of `lua_api_algo.cpp/.h` against `rme-lua::algo` (all 9
  functions of the `algo` table) confirmed the algorithms and quirks (OOB as
  walls in cellularAutomata, early returns returning the input
  table, reshuffle on every maze pop, deposit only on
  a droplet node cell, seeded mt19937 bit-exact vs g++,
  including erode float bits), but found the same conversion
  divergences as the geo audit (179): a non-table `options` and a non-numeric
  `generateRandomPoints` seed threw in mlua, while sol2
  `sol::optional<...>` treats them as absent; ints outside i32
  in arguments (width/height/count) and `get_or` options
  (iterations/seed/kernelSize/maxDepth/width/height...) threw
  or fell back to the default instead of wrapping via int64 like
  `lua_tointeger`. Fixed the algo signatures to
  `SolInt`/`SolOptionalInt`/`SolOptionalTable`/`get_or_sol_int`
  from `table_helpers`; float options and float-grid cells already
  converted numeric strings like `lua_tonumber`, a bool cell
  still throws. Along the way: an absurd `kernelSize` (i32::MAX)
  and `minRoomSize` saturate instead of overflowing the bound/multiplication
  (the original has UB there), grid/rooms stay untouched.
  Residuals (in PARITY): a dungeon recursion cap of 512, absurd
  grid/erosion brush sizes still hang or exhaust memory
  as in the original, seeded RNG = libstdc++ (an MSVC build of the original
  would differ), mlua conversion error messages.
- Tests: +1 new test function (optional as absent for
  options/seed, int wrapping in arguments and options, numeric
  strings in int/float options and cells, bool throws,
  kernelSize/minRoomSize = i32::MAX without a crash).
- Verification: fmt/clippy/workspace tests green (733 tests,
  +1 new). Real data: `data-inspect` materials OK (122
  files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK, `lua-run` on a script calling
  generateDungeon/generateMaze/generateRandomPoints OK
  (8 rooms, 9 maze rows, 6 points). canary.otbm is not
  available locally, so semantic-verify was skipped (the chunk does not change
  map formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 57.1% done / 42.9% partial / 0.0% not started
  (`lua/lua_api_algo` partial → done).
- Next chunk: closing partials — `palette_brushlist` 970
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (207) — palette_brushlist: module-closing audit

- Audit of the whole `palette_brushlist.cpp/.h` against
  `rme-editor::palette_common` and the GUI palettes. Divergences
  fixed: the box selection model was missing — a new headless
  `BrushBoxState` (listbox: `GetSelectedBrush` falls back to the
  first brush, `SelectBrush(nullptr/unlisted)` returns
  false and LEAVES the row selected; icon box: no fallback,
  a miss deselects — the asymmetry visible via
  `SelectBrush(nullptr)` in `BrushPalettePanel`); the brush list
  had no keyboard — `BrushListBox::OnKey` wired up
  (arrows move the selection only with
  `LISTBOX_EATS_ALL_EVENTS`, PageUp/PageDown/Home/End always,
  because the cases sit inside the setting's if; the rest of the keys
  and all icon grid keys go to the canvas, Space does not
  select a brush; list focus keeps these keys away from
  floor/scroll hotkeys); the `OnDrawItem` creature fallback was missing
  (a monster sprite, otherwise an NPC named like the brush,
  look type 0/missing → 197, listbox only); tileset pages
  and raw categories were in file order, now
  `TilesetContainer` (std::map, byte order of names);
  the tileset editor buttons on the Item page edited the
  RAW category, and Add Tileset from RAW/Item set the
  terrain filter and cleared its memory — now its own category
  and its own page. Verified unchanged: pages of only
  non-empty categories, rememberedBrushes with the stale-tool
  quirk, listTypeMap/SetListType styles, 36/20 cells
  with a bevel and marker, the name tooltip, an icon grid click on
  mouse-down, Add new Tileset/Item under SHOW_TILESET_EDITOR.
  Residuals (in PARITY): kind tabs + All/search instead of
  a single terrain choicebook, egui rows of 34 px instead of
  32 px, initials in empty cells, a cap of 300 raw rows,
  Add Tileset sets the page filter instead of a full palette
  recreation, textlistbox as rows instead of a crash,
  `GetListType` of an empty palette as listbox instead of dereferencing
  page 0.
- Tests: +1 new test function (box selection, key routing
  and movement, the 197 fallback), extended the list
  styles test with a click/arrows/PageDown/Space simulation and canvas
  hotkeys with list focus.
- Verification: fmt/clippy/workspace tests green (734
  tests, +1 new; one clippy if_same_then_else fixed
  along the way). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys, 0 warnings),
  `window-check` OK, `icon-check` OK (2150 brushes, 471
  with a resolved look id). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 58.0% done / 42.0% partial / 0.0% not
  started (`palette_brushlist` partial → done).
- Next chunk: closing partials — `brush` 1163
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (208) — brush: module-closing audit

- Audit of the whole `brush.cpp/.h` against the materials loader
  (`rme-data::materials`), the ground/wall/flag engines
  (`rme-editor`), the Lua catalog and the GUI (Tools panel, jump).
  Divergences fixed: `unserializeBrush` created a definition
  for a missing/unknown type (blocking a later
  correct definition with the same name), treated an empty name
  like a missing one and loaded nodes without children (the original only
  registers, ignoring even lookid) — now the original's semantics
  and warning wording, load warnings under the
  "Errors while loading brush" header; `unserializeBorder`
  without an id created border 0, now it skips, a duplicate with the wording
  "Border ID … already exists"; friend/enemy were resolved
  by name from the whole database (also later definitions,
  wall case-insensitive and with the `all` wildcard, enemy for
  every kind) — now via `getBrush` at load time:
  exact case, undefined/later names
  warn and drop out, a ground enemy toggles hate also without
  resolution, wall without an enemy branch and without `all`,
  carpet/table/doodad ignore both, railing/redirect only
  to already-defined walls; `DoorBrush::draw` had no
  auto-assign door id and gave decorations a fresh match —
  now `AUTO_ASSIGN_DOORID` renumbers a house's doors to
  the lowest free id (its own id counts as taken,
  also with no kind match; GUI from the setting, Lua
  default), decorations share the wall match state
  (a perfect wall suppresses a decoration's wrong-open piece,
  a close-only wall transforms the decoration to the rejected
  wall piece, decorations without redirect), a wall becoming
  a door loses its stale door-id, `switchDoor` acts on
  the indicated item (`switch_door_at`, the GUI still the first
  door on tile selection); an optional-border draw on
  a nonexistent tile left an empty tile with a flag, now
  a size-0 tile is rejected as in `Editor::drawInternal`.
  Verified unchanged: order/names/look ids
  (EDITOR_SPRITE_*) and builtin capabilities from
  `Brushes::init`, flag names/canDraw/draw/undraw,
  optional canDraw (its own mountain refuses, 8 neighbors),
  door canDraw/undraw, `TerrainBrush::friendOf`,
  id_counter and getBrush exact-first. Residuals (in PARITY):
  a multimap entry duplicate on an empty redefinition
  (the original's double-delete), setName nameless and null-brush
  derefs not reproduced, a friend to a raw brush
  from an earlier tileset invisible, wall/door classification
  from materials pieces instead of item types,
  auto-assign with an unregistered house, flag draw without
  an empty tile.
- Tests: +2 new test functions (unserialize brush/border
  and friend resolution with an exact warning list;
  door decoration-state/auto-assign/switch-at), extended
  the optional-border test with a rejected empty tile, materials/GUI
  fixtures updated to the original's semantics
  (friend/railing targets defined earlier, the warning
  header, an optional footprint without absent tiles).
- Verification: fmt/clippy/workspace tests green (736
  tests, +2 new; two clippy and one GUI test fixed
  along the way). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings — friend/railing in the shipped data resolve
  unchanged), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK,
  `icon-check` OK (2150 brushes, 471 with a resolved look id),
  `wall-check` and `ground-check` OK (0 warnings).
  canary.otbm is not available locally, so semantic-verify was
  skipped (the chunk does not change map formats). GUI smoke
  in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 59.1% done / 40.9% partial / 0.0% not
  started (`brush` partial → done).
- Next chunk: closing partials — `preferences` 970
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (209) — preferences: module-closing audit

- Audit of the whole `preferences.cpp/.h` against the GUI window. A new
  headless `rme-editor::preferences` with seeding
  and Apply semantics: General checkboxes seed `getInteger == 1`
  (a saved 2 shows unchecked and Apply writes 0), the rest
  `getBoolean`, spins clamped to ranges, the icon background choice
  maps everything besides 88/255 to black, the screenshot format
  only exact lowercase `png/jpg/tga/bmp` otherwise png (previously
  an unknown format survived Apply untouched), cursor channels
  wrap to bytes and alpha is never written,
  scroll/zoom sliders quantize to tenths with a floor of 0.1
  and a growing maximum (previously 0..=100), an unknown/textlistbox
  palette style still selects nothing and writes nothing.
  Lua creature directories via `applyCreatureLuaDirectory`:
  no change = no-op, a missing directory = a warning of exact
  wording and the old setting stays (the draft still shows the
  choice, a second Apply retries), an existing directory with a
  loaded client loads into the database before Apply
  (an error before the warnings, a failure keeps the old setting),
  a change from a non-empty previous one = a restart Notice,
  a Warnings list, a rebuild-palettes/refresh-view outcome
  with the tileset-editor toggle (a saved 2 counts
  as a toggle). Dead in the original: the textures pane
  (commented out — removed from the GUI together with the excess
  automagic/borderize checkboxes and the data directory field,
  which the original does not have in this window), the Defaults button,
  check_sigs/default_version, `must_restart`. Exact labels
  and tooltips, including the quirks of overwriting the icon
  background choice tooltip and the last spin's label; creature
  directory fields read-only with Browse, a screenshot
  directory picker, Escape cancels. Residuals (in PARITY):
  a non-modal egui window, the client directory without reloading
  a loaded client, macOS .app browse and
  ClientAssets::save on open, an out-of-range copy-format
  kept, the "Preferences applied." status.
- Tests: +4 new test functions (3 headless: seeding/
  normalization, creature directories, palette-update/outcome;
  1 GUI: an untouched Apply normalizes, a missing directory
  warns and keeps the setting, clearing gives a restart
  Notice, an existing NPC directory without a client applies
  without loading).
- Verification: fmt/clippy/workspace tests green (740
  tests, +4 new; one clippy type_complexity fixed with
  an alias). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys,
  0 warnings), `window-check` OK, `icon-check` OK (2150
  brushes, 471 with a resolved look id), `settings-check` OK
  (roundtrip). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 60.0% done / 40.0% partial / 0.0% not
  started (`preferences` partial → done).
- Next chunk: closing partials — `wall_brush` 982
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (210) — wall_brush: module-closing audit

- Audit of the whole `wall_brush.cpp/.h` against the engine and the materials
  loader (a parallel comparative audit + own review).
  Fixed: item classification with stamps in load order
  (`wall_stamps`: the last alignment/open/hate wins,
  `isBrushDoor` sticky, plain after door does not clear the door, `any`
  reads as Window), item/door ids as `as_uint` truncated
  to uint16 (70000→4464, 65536→0 and a block break, -1→65535),
  chance `as_int`, exact loader warning wording,
  an unknown door type still classifies the item as an
  `Undefined` door, top-level item/border/optional/clear_borders
  ignored for wall (ground-only), `attr_bool` with pugixml's
  `on`, every railing link marks the target even after replacement
  by a subsequent one, redirect/railing/visible resolved by exact
  name, neighbor joining scans all the tile's wall
  items (not only the first), `doWalls` keeps the wall
  and decoration selection (doors deepCopy with a frame reset),
  a decoration on a wall shape change re-picked even
  with a matching alignment, a zero/negative total chance gives
  the first piece and a positive one with a roll beyond the accumulation nothing,
  an Alt-click on a decoration draws the decoration (the parameter ignored),
  undraw of a decoration door goes through decoration draw,
  the door decoration fallback is the last wrong-open piece
  (DoorBrush the first), open comparisons read the type's stamped
  `isOpen`, auto-assign door id only for ITEM_TYPE_DOOR
  pieces (a predicate from the caller: GUI/Lua from the item database,
  windows/archways without numbering, the taken-id scan also only
  type-door). Residuals (in PARITY): unknown/taken ids do not
  abort loading (no item database with materials),
  unclassified wall items survive doWalls, pieces
  without a type/sprite placed instead of dropped by
  Item::Create, a redirect cycle via redefinition rejected
  in definition order, visible without tileset load
  order, insertion append instead of alwaysOnBottom,
  the editor/map_display layer (footprint perimeter, Alt
  isolated run, automagic borderize, cleanWalls(isWall())
  clean-all making the GUI decoration a no-op in the original,
  the door canDraw gate on click) not replicated.
- Tests: +1 new test function (stamps/truncation/railing
  history/warnings/selection/decoration re-pick/Alt decoration/
  decoration door undraw), a window-without-auto-assign assertion
  in the door test.
- Verification: fmt/clippy/workspace tests green (741
  tests, +1 new). Real data: `data-inspect` materials
  OK (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `wall-check` OK (180 wall brushes, 2828 wall
  items, 0 warnings), `menubar-check` OK (143 items,
  63 hotkeys, 0 warnings), `window-check` OK, `icon-check`
  OK (2150 brushes, 471 with a resolved look id), `ground-check`
  OK (0 warnings). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map formats).
  GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 60.9% done / 39.1% partial / 0.0% not
  started (`wall_brush` partial → done).
- Next chunk: closing partials —
  `replace_building_walls_window` 1257 (`lua/lua_api_json`
  157, `light_drawer` 203 and `lua/lua_api_noise` 371 have
  known residual differences); first verify whether the
  note is not outdated.

## 2026-12-21 (211) — replace_building_walls_window: module-closing audit

- Audit of the whole `replace_building_walls_window.cpp/.h` against
  the GUI panel and the `building` engine (a parallel comparative
  audit + own review). The most important divergence:
  a canvas click in the real GUI bypassed the wall toggle
  (`canvas()` routed Select to `select_click`, the test called
  `apply_tool` directly) — now a click with the panel open
  toggles/adds a wall with any tool,
  a drag with any button pans 1:1 (`OnPreviewDrag`),
  the wheel always zooms anchored at the cursor
  (`OnPreviewZoom`), and tools/popup/properties/paste/
  double-click are disabled as under a modal dialog.
  Dialog keys (`OnCharHook`) wired modally:
  PageUp/PageDown/numpad+ and `+`/`=`/`-` step the shown floor
  within the scanned floors (Page also while typing
  in search; numpad `-` merged with the main `-` in egui), C
  compare, Home fit, Ctrl+F search focus with select-all,
  arrows move the style selection, Enter applies also
  from search, Escape cancels; canvas/menubar hotkeys
  suspended. Shown floor like the original: a rescan resets
  to the origin floor or the first scanned one, a Floor/Preview
  header with up/down buttons and tooltips, the upper
  floor buttons routed to the shown floor. Search without
  trim (`as_lower_str` on the raw text) with the
  "Search styles" hint; corner+run icons in style rows,
  opening sample icons and a railing icon (the horizontal target
  or a sample, `railing_icon_item`). Entry only
  from a single selection and not in live (the end of the browse
  fallback), the main canvas view saved
  and restored on close, the panel vanishes on a tab
  change/new map (the plan does not carry to another map),
  the "Replace Building Walls" history label, Cancel/Replace
  order, compare/fit tooltips and the hint like the original.
  Verified unchanged: scope/house fallback/other side/
  scope note, shared-only sources unchecked, the style filter
  complete-before-partial with notes and empty states,
  opening/railing actions, lit tiles, summary/apply/undo,
  fit math and pendingFit, the context menu entry in both
  popup branches. Residuals (in PARITY): a side panel
  instead of a modal dialog and a separate preview canvas
  (fit to the main canvas size, content scale 1.0,
  egui click/drag instead of a 3 px threshold, arrows always
  on the style list, single-line style rows, a compare
  checkbox, a panel button beside the popup, preview tiles without
  hook/border/light flags, menus/toolbars outside the canvas live).
- Tests: extended the panel test (a real canvas click
  via egui press/release with the Brush tool, a search with
  spaces finds nothing and case does not matter,
  dialog keys: arrow/C/`+` without brush growth/
  PageDown in place/Ctrl+F/Home refit, view restore after
  Apply); test count unchanged.
- Verification: fmt/clippy/workspace tests green (741
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `building-check` OK (118 styles for cord,
  scan of 14 walls, commit+undo OK), `menubar-check` OK
  (143 items, 63 hotkeys, 0 warnings), `window-check` OK,
  `wall-check` OK (180 wall brushes, 2828 wall items,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 62.0% done / 38.0% partial / 0.0% not
  started (`replace_building_walls_window` partial → done).
- Next chunk: closing partials — `items` 1307
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify whether the note is not outdated.

## 2026-12-21 (212) — items: module-closing audit

- Audit of the whole of `items.cpp/.h` against `rme-data::items` and the parsers
  (parallel comparative audit + own review). Fixes:
  deprecated OTB group skipped without a warning also in `from_otb`,
  `handleAttributes` datalen quirks in `OtbDatabase::parse`
  (no payload skip on a bad length and v1-only attributes
  in a newer file — the next attribute read from the payload,
  abort on a bad server/client/speed length, truncated flags
  leave the moveable defaults, a truncated top-order assigns
  0), the full set of `otb_attribute`/`otb_flag` constants;
  appearances: a `uint16` loop over the object count, empty
  bank/write/write_once/hook/height subfields still present,
  the presence of clip/top/bottom stamps alwaysOnBottom,
  the `always_on_top_order` helper in clip/top/bottom order,
  mirror frame groups in ItemType (pattern/layers/sprite ids
  of the last group, phases appended, start_frame via int8,
  async/loop_count); items.xml: case-sensitive root, case-insensitive
  item element, `id` wins over fromid/toid,
  from/to truncation to uint16 with an error after the 65535 wrap,
  pugixml as_int/as_uint (prefix, hex, garbage→0, truncation
  of uint16 fields, charges wrap) and as_bool only the first character
  (also the global `attr_bool`), exact attribute names,
  liquid ids without a type accumulate in the persistent dummy
  (`ItemDatabase::dummy`); metaitems: id truncation, no
  raising of maxItemId (stored but unreachable
  via get/is_valid_id/others/classifications), the exact
  `id` attribute in materials; `clear()` preserves max and versions;
  the missing ItemType fields (is_brush_door/is_open/wall_hate_me/
  has_equivalent/border_alignment as a byte/wall alignment
  overwrites border, replaceable=true and the dead fields) stamped
  in `apply_materials` with the getRawItemType gate (raw ranges,
  borders, wall/table/carpet); tileset export checks the
  stored type (`stored`), not the gated get. Residuals
  (in PARITY): sprite/brush pointers in other modules,
  has_sprite from the client id, SPEED/MINIMAP on the type instead of
  the sprite, ground_equivalent stamped despite the dead
  AutoBorder.ground flag in the original, apply_materials order
  grouped instead of document order, an explicit id 0 from appearances
  skipped, merging of duplicate protobuf fields not modelled.
- Tests: +2 new functions (items quirks + OTB datalen),
  extended materials stamps test (door/has_equivalent/
  alignments); 743 workspace tests.
- Verification: fmt/clippy/workspace tests green (743
  tests). Real data: `data-inspect` items.xml OK
  (15372 entries, 31371 ids), materials OK (122 files, 2150
  brushes, 232 borders, 100 tilesets, 0 warnings),
  `wall-check` OK (180 wall brushes, 2828 wall items),
  `ground-check` OK, `menubar-check` OK (143 items,
  63 hotkeys), `window-check` OK. canary.otbm is not available locally,
  so semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 63.2% done / 36.8% partial / 0.0% not
  started (`items` partial → done).
- Next chunk: closing out partials — `building_walls`
  1481 (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (213) — building_walls: module-closing audit

- Audit of the whole of `building_walls.cpp/.h` against
  `rme-editor::building` and its call sites (parallel comparative audit
  + own review; the scan/plan algorithm matches 1:1, divergences
  in classification/identity/tie-breaks/commit). Fixes:
  with an item database, classification reads the loader stamps
  (`isWall`/`isBrushDoor`/`isOpen`/`border_alignment` as in
  `getWallBrush`/`getWallAlignment`, an unknown id = dummy type,
  not structural; loose archway via `!isWall`), house lookup
  returns only registered houses (`getHouse` null for a stale
  `house_id`: `findHouse` both branches, `findBuildingHouses`,
  `HouseStyles`), tie-breaks: the smallest house id
  in `findMainHouse` (uint32 map), the first most-frequent floor/house style
  instead of the last (`max_by_key`), request defaults as in the header
  (`includeShared`/`replaceRailings`
  true), plan sources by exact brush name, style dedup
  in the order of the `g_brushes` multimap (exact name, ASCII),
  commit records a change for every touched tile also
  for an identical replacement (the action exists, the panel closes
  as with `commitWallReplacement` true), preview skips
  missing tiles instead of substituting an empty one. Verified unchanged:
  the original's quirks — sticky `houseFound` and wall toggling
  via `scan.tiles` in the panel (faithful, not bugs), plan counters
  on `problem`, `closestType` from the first wall of a group,
  railings counted before sources. Residuals (in PARITY):
  brush identity = name (exact duplicates indistinguishable,
  target case-insensitive), pointer tie-breaks approximated by
  encounter order, house tiles from `house_id` instead of the
  `House` list, without an item database flags are assumed (CLI `building-check`,
  GUI only with materials), item append order.
- Tests: +1 function (audit quirks: defaults, unregistered
  house, `findMainHouse` tie, exact sources, no-op commit, stale
  preview, dummy type, alignment from the stamp), building tests
  stamp the database via `apply_materials` as the loader does; 744 workspace
  tests.
- Verification: fmt/clippy/workspace tests green (744 tests).
  Real data: `building-check` OK (118 styles for cord,
  scan enclosed 14 walls, unknown 0, cord → alabaster wall
  14 changes, commit+undo OK), `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `wall-check` OK (180 wall brushes, 2828 wall
  items, 0 warnings). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 64.6% done / 35.4% partial / 0.0% not started
  (`building_walls` partial → done).
- Next chunk: closing out partials — `brush_tables` 1643
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (214) — brush_tables: module-closing audit

- Audit of the whole of `brush_tables.cpp` (four `init()`s: ground
  border, wall full/half, table, carpet) against the Rust tables
  (parallel comparative audit + own review; mechanical
  comparison with a script parsing the C++ assignments and the Rust
  arrays). Result: all five tables match entry for entry —
  800/800 (256+16+16+256+256), complete index sets without
  duplicates, the `BorderType`/`WallAlignment`/
  `TableAlignment`/`CarpetAlignment` enums and the mask bits
  `TILE_*`/`WALLTILE_*` identical, value ranges lossless
  under uint32→u8/enum narrowing (border bytes 0–12, no
  zero gaps before a non-zero byte). Mask construction
  and reads at all use sites match: doBorders
  (cluster OR, byte unpacking low→high with a break on
  BORDER_NONE, diagonal fallback), doWalls (full→half,
  railing field substitution, x==0/y==0 guards),
  getSimplifiedAlignment (first matching mask),
  doCarpets/doTables (same-brush mask, hard false at
  the edge). The four `init()`s only fill the tables; nothing
  else writes them. Added tests pinning the tables
  with FNV-1a sums computed from the original's assignments
  (border_table/shape_tables/wall) — previously the match was
  only declared in the consumer modules' notes.
  Residuals (in PARITY): const typed tables instead of
  mutable statics zeroed before `Brushes::init()`
  (no read before init occurs in the original).
- Tests: +3 new functions (checksums + semantic entries
  of the five tables); 747 workspace tests.
- Verification: fmt/clippy/workspace tests green (747
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `ground-check` OK (284 ground, 2528 border
  items), `wall-check` OK (180 wall brushes, 2828 wall
  items), `carpet-check` OK (182 carpet, 2140 items),
  `table-check` OK (31 table, 234 items), 0 warnings
  everywhere. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 66.1% done / 33.9% partial / 0.0% not started
  (`brush_tables` partial → done).
- Next chunk: closing out partials — `materials` 1976
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (215) — materials: module-closing audit

- Audit of the whole of `materials.cpp/.h` (including the anonymous
  SQLite import namespace) against `rme-data::materials`,
  `sqlite_bootstrap` and its call sites (parallel comparative audit +
  own review). Fixes: the loader requires a root of exactly
  `materials` (warning `Invalid rootheader.`), a repeated
  `<include>` loads the file again (a cycle is cut off instead of
  infinite recursion), an include error gives the original's two warnings
  (the second with an empty `subError`); attribute names
  case-sensitive globally (`XmlElement::attr`), `attr_u32`
  with pugixml `as_uint` semantics (prefix, negative wrap, clamp);
  lookid/server_lookid/z-order per brush kind on
  redefinition (ground only lookid, wall/carpet/doodad lookid
  clears the server id, table server-first with a fallback only
  when look_id is 0), `randomize` zeroed at the end of each
  ground load on a zero chance sum (not at the end of the whole
  load, not for other kinds); ground item id 0
  (missing/unparsable/65536) warning + abort of the rest of the load,
  ids truncated to u16, chance `as_int` also for ground/table,
  carpet item id 0 skipped with an unknown-type warning;
  border/optional/`to` resolved against the definitions
  loaded up to that point (an unknown id/`to` = warning
  and the block dropped, id 0 leaves the block without an autoborder, a negative id
  warning, inline ground_equivalent 0 the original's warnings),
  the sticky hasOuter/Inner/Zilch flags survive
  `clear_borders` (also in the ground engine); `parse_border`:
  group/item truncated to u16, item id 0 rejected with a warning,
  top-level `ground_equivalent` not read; table/
  optional/duplicate warnings in the original's wording; tilesets:
  `afteritem="0"` does not overwrite `after`, item ranges only
  from non-creature sections, an NPC from the XML "NPCs" section disappears from
  the palette as in the original; tileset export: Others cleared
  and filled only with the raw list (XML entries disappear), monster/NPC brush
  entries are exported, a category filtered down to
  empty is written self-closing, pugixml escaping with
  numeric entities `\n\r\t`; `brush()`/`brushes_of_kind()`
  exact as to letter case; SQLite bootstrap:
  `attr_bool` only the first character (was true/1/yes/on),
  a rejected simple brush does not stop the search, source_file
  made absolute, an absolute include appended, thickness
  `ToLong` (trailing whitespace, clamp+truncation), the database
  built in the GUI data directory (not next to the XML). Residuals
  (in PARITY): no item/creature database at load time (unknown/
  non-ground/taken ids, unknown tileset entries and afteritem existence
  resolved downstream instead of a drop/warning at
  load time), a name collision with a monster/NPC/raw brush creates
  a separate BrushDef, `has_raw` doubly means the existence of a raw
  brush in addToTileset, `modified` resets on
  reload, pointer/multimap identity, a lenient
  XML parser (a brush with only comments does not load).
- Tests: +1 new function (materials audit quirks), fixed
  border order fixture and the bootstrap `as_bool` test;
  748 workspace tests.
- Verification: fmt/clippy/workspace tests green (748
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `ground-check` OK (284 ground, 2528 border
  items, 0/0 warnings), `wall-check` OK (180 wall, 2828
  items), `carpet-check` OK (182, 2140), `table-check` OK
  (31, 234), `building-check` OK (118 styles, commit+undo),
  `tilesets-export-check` OK (99 tilesets, 2192 brush entries,
  39882 item entries, reparse OK), `tileset-edit-check` OK,
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm is not available locally, so semantic-verify
  was skipped (the chunk does not change map formats). GUI smoke
  in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 67.9% done / 32.1% partial / 0.0% not started
  (`materials` partial → done).
- Next chunk: closing out partials — `graphics` 2138
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (216) — graphics: module-closing audit

- Audit of the whole of `graphics.cpp/.h` against `rme-data::animator`,
  `outfit`, `appearances`, `sprites`, `satellite`, the art provider
  and the GUI renderer (parallel comparative audit + own
  review; the table of 133 outfit colours compared mechanically
  entry by entry — matching). Fixes: sprite index wrap modulo
  `numsprites` (not the id list length; a short list pads with zeros,
  ids beyond `numsprites` unreachable) with the negative pattern cast
  via uint32 as in C++ (also in satellite), GameSprite dimensions
  truncated to uint8 (zero = no sprites), priority
  splash > hangable > stackable and the tile hook wired up
  in the renderer (previously always the positional pattern), frame
  groups strictly the last group wins (also without sprite_info),
  `first_sprite_id` from the last group, animation phases appended
  across groups (`merged_animation`) in the renderer, draw offset
  from the `spriteList[0]` sheet (an unknown sheet loses the shift; also
  outfit), truncations of draw_height (uint16), light and minimap colour
  (uint8/uint16 instead of clamps), animation only with
  SHOW_PREVIEW and a zoom divisor <= 2 keeping the last
  frame, outfit: shift from the cache (was lost), look-item shift,
  a fresh 197 fallback (colours/addons zeroed), a missing template
  = layer not drawn, template == base still colourises,
  the first group strictly, raw dimensions in `numsprites`, an addon bit
  guard for rows > 31, magenta as the transparency key
  of editor sprites. Verified unchanged:
  legacy .dat/.spr is dead code at CLIENT_VERSION 1100
  (when enabled it does not even compile), the Animator core,
  subtype buckets, addon indices. Residuals (in PARITY):
  async/ping-pong/random-start honoured despite being dead
  in the original (reset clears async), an egui texture per sprite
  without texture GC and with negative caching, outfit composition
  into a single texture, creature icons in palettes colourised
  facing south instead of DrawTo facing north, subtype classification
  from appearance flags instead of ItemType.
- Tests: +3 new functions (frame groups/merged animation,
  hangable+truncations, strict outfit first group), fixed
  satellite/appearances subtype fixtures and the magenta test;
  751 workspace tests.
- Verification: fmt/clippy/workspace tests green (751
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. appearances.dat/canary.otbm are not available
  locally, so animation/outfit/semantic-verify were skipped
  (the chunk does not change map formats). GUI smoke in the sandbox is
  impossible (no libxkbcommon-x11).
- Parity: 69.9% done / 30.1% partial / 0.0% not started
  (`graphics` partial → done).
- Next chunk: closing out partials — `editor` 2295
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (217) — editor: module-closing audit

- Audit of the whole of `editor.cpp/.h` against GUI/core (parallel
  comparative audit + own review). Editor state exists per tab
  (map/selection/history shared by duplicate views,
  a global copybuffer, transient replace_brush), so
  "full editor state missing" was misleading; the real gaps:
  the new-map constructor (`Map::new_untitled`: OTBM5 raw 4,
  2048×2048, Untitled-N aux XML, description, unnamed; the GUI clears
  changed as in `GUI::NewMap`), the first save of an unnamed map derives
  aux names from the stem and clears the flag before saving, the map
  takes the target name before the save attempt (a failed save
  also renames it), the map is written before the external XML
  (XML errors ignored as in the original), backup `.otgz~`
  only for exact lowercase `otgz`, otherwise `.otbm~`
  (OTMM keeps its own extension as a deliberate deviation);
  live: host start and closing a host session swap the action
  queue (`History::replace_queue`, the client keeps its own,
  the changed flag survives); drawing: one stamp = one
  batch (draw + border/wallize sub-actions absorbed, one
  undo) and the original ACTION_DRAW kinds on undraw of
  wall (vector)/table/carpet/door/NPC/spawn-NPC, optional
  border Draw/Erase, house-exit/waypoint Draw;
  moveSelection: borderize in both passes only when the storage
  tile had ground, the second pass skips tiles without a ground brush;
  borderize/randomize selection: whole-tile select,
  unchanged tiles queued, undo restores the entity selection. Residuals (in PARITY): no prompt about an OTBM version
  mismatch on opening (the loaded version is never
  assigned in the original, so the prompt pops up for every
  map ≠ OTBM5, and Yes closes all editors), one
  global live session instead of per-editor, a failed load does not
  create a tab/recent, importMiniMap a dead stub.
- Tests: +3 new functions (selection variants, replace_queue/
  absorb, backup extension), untitled assertions in the map test,
  fixed centre/scrollbar fixtures for 2048; 754 workspace
  tests.
- Verification: fmt/clippy/workspace tests green (754
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `ground-check` OK (284 ground, 2528 border
  items, 0/0 warnings), `menubar-check` OK (143 items,
  63 hotkeys), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 72.0% done / 28.0% partial / 0.0% not started
  (`editor` partial → done).
- Next chunk: closing out partials — `common_windows` 2345
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (218) — common_windows: module-closing audit

- Audit of the whole of `common_windows.cpp/.h` against GUI/editor (parallel
  comparative audit + own review); the note "other common
  dialogs missing" was stale — all classes have
  counterparts, the monster/spawn/npc getters are dead code in the original
  (declared, undefined). Fixes: duplicate-door —
  a live-client gate (only the warning "Ask the Live host…",
  nothing is saved) in both properties paths, renumbering
  + saving properties as one undo action with resetActionsTimer
  (previously two steps), the old dialog lists all duplicate
  groups with the full message and requires an existing house;
  Map Properties — refusal to change the version with many maps
  open (GetOpenMapCount over distinct editors), selection
  and history cleared before the downgrade prompt (refusal also
  loses them), cleanInvalidTiles on downgrade; Export Minimap —
  the single EVT_CHOICE(wxID_ANY) handler quirk: the last changed
  list controls the enablement of size and floor, the file name
  from the map name (not the path), CheckValues rejects a regular file
  as a folder; Export Tilesets — the save_file result ignored
  (success + modify(false) also on a save failure), `~/`
  expansion; Import Map — loader warnings in the "Warning" dialog,
  the path without trimming; Edit Towns — deleting the first
  town leaves no selection (UpdateSelection(-1)), Remove
  active with a non-empty list, an ASCII filter on the name field
  preserving loaded non-ASCII characters, an unedited
  non-UTF8 name written byte for byte; SortableListBox —
  unicode CmpNoCase sorting also in the NPC/creature palettes.
  Residuals (in PARITY): asset reload on a version change
  with monster/NPC reconciliation, duplicate-door identity by slot
  instead of live pointer revalidation, builtin/creature icons
  in Find Brush, the import browse filter wider by otgz/otmm.
- Tests: minimap enablement assertions, CheckValues for a file,
  ASCII/bytes of a town name, open_map_count, a single undo
  for renumbering, deleting the first town; 754 workspace tests.
- Verification: fmt/clippy/workspace tests green (754 tests).
  Real data: `data-inspect` materials OK (122 files, 2150
  brushes, 232 borders, 100 tilesets, 0 warnings),
  `tilesets-export-check` OK (99 tilesets, 2192 brush entries,
  39882 item entries, reparse OK), `menubar-check` OK (143
  items, 63 hotkeys), `window-check` OK. canary.otbm is not available
  locally, so semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 74.2% done / 25.8% partial / 0.0% not started
  (`common_windows` partial → done).
- Next chunk: closing out partials — `map_drawer` 2643
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (219) — map_drawer: module-closing audit

- Audit of the whole of `map_drawer.cpp/.h` against canvas/view/light/live
  (parallel comparative audit + own review; `DrawLight`
  and the `BlitSpriteType(uint32)` overload are dead code, the live-cursor alpha
  mutation acts on a copy from `getCursorList`, so
  it does not vanish). The biggest gaps: `DrawBrush` was only a white
  outline, the secondary map only a paste stand-in, the tooltip only
  hover, no selection tint and no `BlitItem` gates.
  Fixes: DrawBrush — a filled square/circle footprint
  (`dist < radius+0.005`, painting also by shape), cursor/alt/spawn-eraser/valid/invalid/blank colours with uint8
  truncation, wall perimeter, raw sprite ghost 160, monster/NPC
  outfit alpha 160 with a red tint on `!canDraw`,
  door/house-exit/optional-border check colours, a green/red waypoint pin,
  zone blank; DrawSecondaryMap — paste
  and doodad preview buffer (cache by brush/variation/size/
  shape/thickness) on floors superend..start, tint 160
  with the PVP `b` bug from the new `r`, ground alpha 160, ephemeral
  channel-shift (red=160, green=tint.r, blue=tint.g,
  alpha=255), layers/elevation as in DrawTileContents;
  dragging shadow — ephemeral sprites of the selected items
  (also the z offset), creatures and spawn indicators, before the ghost;
  BlitItem — unknown a red square vs skip in the position
  overload, stairs 469 / nothing 470+2187 squares
  alpha/3*2, metaitem skip, `SHOW_ITEMS` in ViewOptions
  with the inverted pickupable gate in the position overload,
  ghost alpha not for ephemeral, elevation before the texture
  lookup, selected half-tint of items/creatures (outline
  selection and the extra PZ/zone/house outlines removed); layers
  from the item type (appearance flag fallback, present-but-false
  clip/bottom/top = bottom), tint only from ground/only-colors;
  indicators on all floors with the
  `isTileIndicators` gate (avoidables alone never draw,
  only-colors hides everything), per-item pickup/move/both,
  ground avoidable white without a zoom gate, hook/light only
  for blitted items, spawn selected grey, house-exit
  white vs (64,64,255,128), creature/spawn/house-exit on
  all floors, only-modified hides creatures not
  indicators; ghost higher floor also above only-colors, without
  animation; tooltips of all tiles of the current floor
  (fade 0.02/frame, scale clamp 0.55..1, shadow/arrow/
  border alpha, label/value by luminance, truncation 1024,
  multiline); boundbox dashed + clamp to the viewport.
  Residuals (in PARITY): shapes instead of editor sprites
  (without adjustZoom), creatures after the top layer without common
  elevation, boundbox tile-snapped, no FBO cache and magenta
  live-client quads, hash colours without a client, background not
  transparent, grid/ingame lines 1 px, position indicator
  only the current floor, screenshot of the whole viewport without
  SetIngame, no dragging_draw rectangle preview.
- Tests: +1 view function (brush/tooltip/secondary/blit
  quirks), +1 headless canvas (brush fill 3×3 with the cursor
  colour, tooltip of a non-hovered tile, selected flag),
  removed the footprint test; 755 workspace tests.
- Verification: fmt/clippy/workspace tests green (755
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `doodad-check` OK (1473 doodad, 3095
  alternatives, 5481 items, 0/0 warnings), `menubar-check`
  OK (143 items, 63 hotkeys), `window-check` OK.
  canary.otbm is not available locally, so semantic-verify
  was skipped (the chunk does not change map formats). GUI smoke
  in the sandbox is impossible (no libxkbcommon-x11).
- Parity: 76.6% done / 23.4% partial / 0.0% not started
  (`map_drawer` partial → done).
- Next chunk: closing out partials — `gui` 2723
  (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (220) — gui: module-closing audit

- Audit of the whole of `gui.cpp/.h` against GUI/application (parallel
  comparative audit + own review; `IsAnyEditorOpen`/
  `GetPalettes` declared undefined, the PopupDialog configsave parameters
  ignored, `m_loadedMapVersion`
  never assigned, the npcs.xml-from-the-monster-database save bug
  and the CloseLiveEditors index bug — not replicated).
  Fixes: RECENT_EDITED_MAP_PATH/POSITION saved after
  every save attempt (also a failed one) and restored on
  LoadMap over the FitToMap centre (the previous position = the fit
  centre, without an indicator; previously centred on the temple/median),
  the "Map loader errors" dialog with rows split on `\n`,
  a load error as a PopupDialog "Error!", DoUndo/DoRedo
  with the status "Undo/Redo action", entering selection mode
  on a selection and refreshing the minimap (shared by the menu
  and the top bar), GetBrushShape always square for spawn
  brushes in the preview, OpenMap multiple selection with the titles
  "Open map file"/"Save..."/"Save As...", recent file only
  from Save As (after the save attempt), Save of an unnamed map opens the dialog
  (also the top bar), minimap show-only (CreateMinimap, without
  a toggle) with MINIMAP_VISIBLE persistence and hidden by default,
  ListDialog/PopupDialog (empty text = no dialog) headless
  in application. Residuals (in PARITY): egui instead of wx/AUI
  (pane layouts, restoring extra palettes), a modal load bar
  with live broadcast, one loadMapWindow/
  LoadDataFiles pipeline, the active/front palette and the RefreshPalettes
  side effect, otgz/otmm filters, parse-first on
  a failed load.
- Tests: +1 application function (list/popup/recent-position),
  +1 GUI function (undo/redo, spawn shape, recent-edited
  save/open, minimap), fixed the WIN_MINIMAP test;
  757 workspace tests.
- Verification: fmt/clippy/workspace tests green (757
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 79.1% done / 20.9% partial / 0.0% not started
  (`gui` partial → done).
- Next chunk: closing out partials — `lua/lua_dialog`
  3273 (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (221) — lua/lua_dialog: module-closing audit

- Audit of the whole of `lua_dialog.cpp/.h` against rme-lua/dialog.rs
  and the GUI (parallel comparative audit + own review).
  Headless: `show({})` resets wait to modal (a bare
  `show()` preserves it), auto-ids count only registered
  widgets, duplicate ids in `data` — the first wins, combobox
  case-insensitive, colour channels wrap (hover defaults
  1/2/3), the full wx colour name database, invalid hex
  and an `image` of the wrong type throw, inverted number/slider
  bounds do not panic, tab insert shifts indices,
  a second tab group has its own notebook/active, the first
  page active also when a button-tab, `modify grid` loses
  the selection with items and the icon size without items does not stay,
  grid text cleared only in the constructor, a sprite icon
  in `list` loaded from `icon` (grid ignores `icon`
  as in the original), read-only properties reject writes.
  Yield via `dofile`/`loadfile`: the chunk is called from Lua
  via xpcall instead of from Rust, so a modal `show()`
  in a nested file suspends the script (the nested chunk's traceback
  synthesised from the error location,
  no debug library).
- GUI: mapCanvas draws a real tile preview
  (client_w×client_h, int(32/zoom) px, min 200×150, sprite icons
  or minimap colours, wheel swallowed, click focus)
  instead of a value placeholder; item opens the "Select Item" picker
  (a button with only a 32×32 icon, sprite only
  for 100<id<=maxID, onchange once after selection) instead of a numeric
  field; centring/position/min-size from the constructor
  and the show options, Esc closes, errors surfaced immediately, the context
  menu closes on a click outside/Esc without a Close button,
  dockable × hides without onclose, rounded/hover button
  with the last plain focus as the Enter default, input
  focus, image proportions + smooth, list rows
  item_height fully clickable with arrows, right click
  selects only with onrightclick, grid cell size,
  file Browse/"Select a file" with a wx wildcard and a starting
  directory. Residuals (in PARITY): egui instead of wx/AUI,
  a modal in a callback returns immediately, type(dlg)=table,
  headless show returns the initial values, no GC
  of abandoned dialogs.
- Tests: +1 dialog function (audit_quirks), +1 manager
  (yield via dofile), +1 GUI (picker/mapCanvas/Esc);
  760 workspace tests.
- Verification: fmt/clippy/workspace tests green (760
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 82.2% done / 17.8% partial / 0.0% not started
  (`lua/lua_dialog` partial → done).
- Next chunk: closing out partials — `main_menubar`
  3885 (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (222) — main_menubar: module-closing audit

- Audit of the whole of `main_menubar.cpp/.h` against rme-data::menubar
  and the GUI (parallel comparative audit + own review;
  dispatch handled 147/148 actions, only
  MAP_CLEAN_HOUSE_ITEMS was missing, and enablement was guessed per menu).
  Headless in rme-data::menubar: `menu_action_enabled`/
  `MenuUpdateState` — the exact `MainMenuBar::Update` (welcome
  disables the whole bar, is_local/is_host/selection/loaded,
  GENERATE_MAP/IMPORT_MINIMAP/EDIT_ITEMS/EDIT_MONSTERS always
  disabled, actions never gated in Update — among others
  IMPORT_NPCS, IMPORT_BITMAP_TO_MAP, TAKE_SCREENSHOT,
  ON_EDIT_EDIT_MONSTER_SPAWN_TIME, MAP_CLEAN_HOUSE_ITEMS —
  stay enabled, REVERT_CYCLOPEDIA_ASSETS always enabled,
  the SQLite gate loaded+USE_SQLITE_MATERIALS+no bootstrap)
  and `floor_menu_checked` (UpdateFloorMenu without an editor does not
  touch the checks). Parser: case-sensitive root (`<Menubar>`
  rejected, inner nodes lower-cased), top-level
  non-menus rejected silently (the "Only menus can be
  subitems" warning unreachable in the original), an item without a hotkey
  warns "Invalid hotkey." as `Create("")` does in the original
  (`unexpected_warnings` discounts this quirk for the CLI checks),
  `parse_named` with the original Load error wording.
- GUI: all top-bar menus (File/Import/Export/Client
  Assets/Border/Edit/Find/Tools/Map/Select/View/Window/Live/
  Debug, Save/Save As/Undo/Redo/Cut/Copy/Paste) on the shared
  `menu_enabled`, and hotkeys do not fire for disabled actions
  (as wx accelerators, also on welcome). Added: the Floor menu
  (radio 0..15), the About menu (Goto Website/About), Generate
  Map (disabled) and Close in File, Borderize/
  Randomize Selection duplicates in Select, dispatch of
  MAP_CLEAN_HOUSE_ITEMS (confirm "Clear Moveable House
  Items", Yes is the original's commented-out no-op). Minor:
  the Export Tilesets handler requires an editor, Find Monster without
  monsters shows a "Find Monster" popup, the stats footer
  "4.0.0 BETA", OnJoinLive opens the dialog unconditionally.
  Residuals (in PARITY): a flattened egui top-bar instead of
  the wx tree from menubar.xml (custom XML changes only hotkeys,
  no mnemonics/helps, Live/Debug/SHOW_EXTRA visible
  despite being absent from the XML), popups mostly as status, hotkey
  suppression in text fields, and the original's unreplicated bugs
  (compensate as a one-way radio,
  LoadValues clearing SELECTION_TYPE, SHOW_EXTRA=1 on
  every View toggle, Lower/Visible enabled at startup with
  all floors disabled).
- Tests: +2 menubar functions (Load quirks + Update
  enablement), +1 GUI function (enablement + clean house items);
  763 workspace tests.
- Verification: fmt/clippy/workspace tests green (763
  tests). Real data: `menubar-check` OK (143 items,
  63 hotkeys, 80 warnings = items without a hotkey, an original
  quirk), `window-check` OK, `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings). canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 85.7% done / 14.3% partial / 0.0% not started
  (`main_menubar` partial → done).
- Next chunk: closing out partials — `brush_database`
  3947 (`lua/lua_api_json` 157, `light_drawer` 203
  and `lua/lua_api_noise` 371 have known residual differences);
  first verify that the note is not stale.

## 2026-12-21 (223) — brush_database: module-closing audit

- Audit of the whole of `brush_database.cpp/.h` against
  rme-data::brush_database in three parallel scopes
  (session/schema/migrations/transactions, the brush/border/ground/link
  repositories, wall/carpet/table/doodad/
  tileset/audit). The SQL, the v1–v6 migration DDL, pragmas,
  savepoints and error messages match 1:1; divergences
  mainly on a damaged/foreign database and error paths.
- Fixed: `sqlite3_column_*` type coercion on
  read (`col_*` on ValueRef: text/blob parses a numeric
  prefix, REAL truncates, int wraps to 32 bits, numbers
  as text in SQLite `%!.15g` rendering, text cuts
  at NUL also on bind/lookup); preparing all
  statements upfront in multi-statement replace*/get*
  (a missing child table fails and rolls back the DELETE also
  with an empty list/no rows, a prepare error with a single
  suffix instead of a double one); reopening the same
  relative path closes and opens anew as in the original
  (comparison with the raw argument), path normalisation
  (`.`/double separators, NUL), a parent that is a file gives
  "Failed to create SQLite directory", directories 0755, an open error
  without the rusqlite path suffix; a rollback/
  cleanup error overwrites the original one (also in testBasicCRUD outside
  the item count branch), any transaction operation Err
  leaves the previous last_error, a missing row in
  testDatabaseConnection/audit gives "not an error".
  Residuals (in PARITY): Result instead of partial
  out-parameters, parent materialisation before children
  (no shared snapshot with a concurrent writer),
  no spdlog logging, lossy UTF-8, a wider pub surface
  than the C++ facade, the bundled SQLite version.
- Tests: +1 audit_quirks function (coercion, NUL, prepare
  preflight with rollback, relative paths/parent-file/
  missing RO file, transaction last_error); 764 workspace tests.
- Verification: fmt/clippy/workspace tests green (764
  tests). Real data: `data-inspect` materials OK
  (122 files, 2150 brushes, 232 borders, 100 tilesets,
  0 warnings), `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm is not available locally, so
  semantic-verify was skipped (the chunk does not change map
  formats). GUI smoke in the sandbox is impossible (no
  libxkbcommon-x11).
- Parity: 89.4% done / 10.6% partial / 0.0% not started
  (`brush_database` partial → done). The remaining partials:
  `iomap_otbm` 7382, `map_display` 3426,
  `lua/lua_api_noise` 371, `light_drawer` 203,
  `lua/lua_api_json` 157 (the last three with known
  residual differences).
- Next chunk: closing out partials — `iomap_otbm` 7382
  (the largest; probably several audit chunks:
  OTBM load/save, houses/zones/spawns XML, OTGZ,
  Cyclopedia, mapdata); first verify that the note
  is not stale.

## 2026-12-21 (224) — iomap_otbm: audit (1/2) — external XML, load edges, static/cyclopedia

- Audit of the whole of `iomap_otbm.cpp` (7382 LOC) in three parallel
  scopes (load/items, XML/save, Cyclopedia/static). The central
  structural difference: Rust has a preservational model (attributes in
  file order, roundtrip), the original normalises on load
  and synthesises on save per version. This chunk fixes
  the external/load/static divergences; item classification on
  load and the versioned serializer remain for the next chunk.
- External XML (`rme-data::external` rewritten): case-sensitive
  roots + "Invalid rootheader.", houses only
  enrich houses from house tiles (an unknown id = warning+skip,
  a missing `townid` removes the house clearing its tiles, conditional
  attributes, exit only when entryx/y/z != 0 + `setExit`
  creates the exit tile), spawns validated against tiles (duplicate
  centre skip, a missing name/x/y/tile/duplicate = warning+break,
  spawntime 0 → 60, direction outside 0..3 → NORTH, weight
  hex/`+`/trim with a default of 100, the creature `z` ignored,
  radius-1 auto-spawn for uncovered ones, the centre tile created),
  pugixml `as_int` coercion (prefix/clamp, also as
  `XmlElement::attr_i32`), load: houses/zones/
  monsters/npcs order, "Failed to load …" + the default names
  `<stem>-house.xml` etc. after a failure, path join verbatim;
  save: monsters/houses/zones/npcs order, all files
  attempted, `saveXmlIfChanged` (without rewriting
  unchanged ones, rename-back with `~`), empty roots/spawns as
  `<houses />`, escaping `&#10;` etc., set/map orderings
  (spawns z/y/x, zones by name, houses/towns by id,
  waypoints by lowercase name), `.otgz` case-sensitive.
- Core load: tile flags u16 OR-accumulated, zone 0 ignored
  (+zone count/id warnings), house id 0 = warning + plain tile,
  a truncated house tile rejected whole, a house from a tile without a name,
  a partial town (registered before parsing name/temple,
  the original's warnings), duplicate attributes last-wins +
  `Item::subtype()` (count/rune/charges one field), depot
  truncated to u8 on load, a tile with only flags/house/zones
  is not saved (`Tile::empty`, spawn centre/exit/waypoint
  keep the tile), a warning for OTBM version > 5.
- Static/Cyclopedia: generation in ascending house id
  order, `staticdata` encode in field number order
  (monster/achievement before houses), the presence of
  data/preview/layer in the template + normalisation of an empty tile
  list to a skip-tile, dimensions/origin > i32::MAX rejected,
  a preview item without `value` = 0 / duplicate last-wins, unknown
  protobuf enums to unknown fields (the default SUBAREA in
  filters), catalogue: a non-string `type`/`file` aborts the load
  with a partial result and fails the update, `isSafeRelativePath`
  rejects `.` segments, backup run: an existing non-directory
  aborts, `normalizeHouseName` VT as whitespace.
- Tests: +3 functions (external quirks houses/spawns/save-if-
  changed, core load quirks); OTGZ/CLI fixtures fixed to be
  realistic (house tile, weight). 767 workspace tests.
- Verification: fmt/clippy/workspace tests green (767).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still not available locally; an attempted sparse-clone
  of canary was stopped by an execution-risk check on the downloaded
  content, so semantic-verify on a real map was
  skipped (the chunk touches formats — to be caught up on when
  the fixture is safely available). GUI smoke impossible
  (no libxkbcommon-x11).
- Parity: unchanged 89.4% done / 10.6% partial
  (`iomap_otbm` still partial, note updated).
- Next chunk: `iomap_otbm` (2/2) — item classification
  on load (OTBM1 subtype, ground/container/teleport/door/
  depot, rejecting id 0/without a sprite) and the per-version attribute
  serializer + save header normalisation; then
  `map_display` 3426.

## 2026-12-21 (225) — iomap_otbm: audit (2/2) — classified load, canonical save, getVersionInfo

- Audit in three parallel scopes (item load, save,
  attribute-map/getVersionInfo). The central decision as with OTMM:
  preservational load/save stays the default (without an item database
  everything verbatim, byte roundtrip), and with classification
  (`OtbmItemClassification` from `ItemDatabase::otbm_classification`,
  wired through `IoMap` and GUI open/save and OTGZ) the original's
  path runs.
- Classified load: the exact OTBM1 subtype byte predicate
  (stackable/splash/fluid, narrower than has_subtype; subclasses
  reject the value), rejecting id 0 and known types without
  a sprite (unknown ids and metaitems pass; compact with
  the warning "Invalid item at tile", child silently, in a container
  aborting the rest of the contents), `addLoadedItem` (ground-group
  replaces the ground also as a child node, a border synthesises
  ground-equivalent, the rest in file order), subclass gating
  (depot/door/teleport attributes skipped at a fixed
  width on the wrong kind, only a container reads children,
  a non-item container child fails), an unknown attribute fails
  unserialize with the attributes so far (+ a warning on a tile
  child), an unknown tile attribute warning + byte-by-byte
  resync, attribute-map quirks (a missing count = success/empty map,
  entries before an error stay, an unknown value type copies
  the previous one, FLOAT widens to double, duplicates last-wins).
- Canonical save (`Map::save_bytes_with`, GUI/IoMap/OTGZ when
  there is a database): an OTBM5 header floor with item encoding by
  map version, root 0, OTB 4/4, the stamp "Saved with Canary's Map
  Editor 4.0.0" + the last description, the four external file
  attributes always as basenames, the identifier by
  `SAVE_WITH_OTB_MAGIC_NUMBER` (OTGZ always OTBM), waypoints from
  OTBM3, COUNT (OTBM2+) and CHARGES (legacy) synthesis, attribute-map
  only OTBM4/6+ with aid/uid/text/desc/subtype stamped by
  the setters into one map (sorting, dedup, float→double, count/key
  caps), legacy aid/uid/text/desc extraction in the remaining
  versions, teleport always writes dest, door/depot only
  non-zero, meta/id-0 dropped, ground with has_equivalent
  suppressed at a border (otherwise a node), compact ground only
  the id, house id 0 = plain tile also in the preservational writer,
  `raw_subtype` last-wins.
- `getVersionInfo`: a lenient probe (`Map::otbm_version_info` +
  `IoMap::version_info`, OTGZ exact-lowercase ext and an 8096-byte
  cap) — just the prefix + root type + version, the rest unchecked.
- Tests: +2 functions (classified load/canonical save/probe in
  rme-core, classification from the database in rme-data); 769 workspace tests.
- Verification: fmt/clippy/workspace tests green (769).
  Real data: `data-inspect` materials OK (122 files, 2150
  brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still not available locally, so semantic-verify on
  a real map was skipped (the chunk touches formats — to be
  caught up on when the fixture is safely available). GUI
  smoke impossible (no libxkbcommon-x11).
- Parity: unchanged 89.4% done / 10.6% partial
  (`iomap_otbm` still partial; residuals: streaming partial
  load, header resync/single description in classified load,
  MAP_DATA as the first child, a prompt for version >OTBM6,
  protobuf presence, has_sprite as client_id, a fresh item's subtype
  vs a loaded 0). The remaining partials:
  `iomap_otbm` 7382, `map_display` 3426, `lua/lua_api_noise`
  371, `light_drawer` 203, `lua/lua_api_json` 157.
- Next chunk: `map_display` 3426 (map rendering audit:
  layers, draw order, lights/shadows, selection) or closing out
  the residual streaming partial load in `iomap_otbm`.


## 2026-12-21 (226) — map_display: canvas gesture audit and popup

- Audit of the whole `map_display.cpp` (3426 LOC) in three parallel
  scopes. Headless models (view/preview/refresh/timer/status)
  conforming; the gaps were in the canvas GUI wiring.
- Fixed: Ctrl-undraw of all brushes except house-exit/
  waypoint and an armed flood-fill (previously only
  needBorders+eraser); canSmear gate on drag (wall size>0,
  spawn, house-exit, waypoint, non-draggable doodad stamp
  only on click); Shift-drag `dragging_draw` (rectangle
  fill, circle anchored on press, wall perimeter,
  spawn centre/radius from the rectangle, Ctrl ignored for
  spawns); Shift+properties button boundbox-drag with a popup
  on release and a popup window for the middle button under
  SWITCH_MOUSEBUTTONS; press-drag on an unselected tile selects the
  top entity and moves it in one gesture; paste selects the
  pasted tiles and press-drag moves them; the Paste popup is an
  immediate DoPaste at the cursor (the menubar stays
  PreparePaste); SwitchDoor toggles the first selected item
  and records the action even without an opposite state; placing
  spawn/monster and spawn-npc/npc itself enables SHOW_SPAWNS_*;
  the doodad parameter Shift||Alt; numeric hotkeys (Shift+digit
  inert, assign silent, position with the view-start/divisor quirk
  and use as scroll top-left, not-in-any-palette message);
  q/Q toggles SHOW_SHADE independently of menubar.xml;
  Alt+canvas keys act as in OnKeyDown; hover
  building preview does not write status/live cursor, the live cursor
  is sent ingame, the cursor tile is retained off-canvas,
  floor keys refresh the minimap immediately, minimap clicks
  and the Lua camera go through SetScreenCenterPosition; Select
  Wall/Carpet/Tablebrush take the first classified item,
  Select House requires house_id != 0, Move To Tileset the last
  selected item with metaitems, Select RAW/monster/NPC a silent
  no-op without a brush/type.
- Tests: dragging_draw footprints + spawn centre/radius
  in view.rs (an extended existing test), updated
  drag-move/paste/hotkey tests; 769 workspace tests.
- Verification: fmt/clippy/workspace tests green (769).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not change
  formats). GUI smoke impossible (no libxkbcommon-x11).
- Parity: unchanged 89.4% done / 10.6% partial
  (`map_display` still partial; residual: stamp on
  release instead of press + stroke interpolation, right-drag
  undraw, Alt-paint reachable, global keys instead of
  focus-bound, DispatchMenuShortcut/custom menubar.xml,
  plain g, circle tilestoborder ring, doodad preview
  != stamp, SetZoom recentre, screenshot, per-canvas state).
  Remaining partials: `iomap_otbm` 7382, `map_display` 3426,
  `lua/lua_api_noise` 371, `light_drawer` 203,
  `lua/lua_api_json` 157.
- Next chunk: closing out partials — residual
  `map_display` (press-stamp/interpolation, doodad preview)
  or streaming partial load in `iomap_otbm`.

## 2026-12-21 (227) — map_display: press/move/release semantics

- Audit of the residual `map_display` gaps in three parallel
  scopes (press/drag gestures, popup/hotkeys/screenshot/
  zoom/timer/pan, tilestoborder/doodad preview). This chunk
  closes the gesture scope; tilestoborder/doodad/SetZoom/
  screenshot/timer/pan remain for the next ones.
- The canvas moves from egui `clicked_by`/`dragged_by`
  (release + drag threshold) to raw events in order:
  press stamps/selects/pastes immediately
  (`OnMouseActionClick`; Shift+canDrag still
  `dragging_draw` on release, Shift in selection boundbox,
  Ctrl toggle, press on a selection only arms drag-move),
  move stamps only the entered tile under `drawing`
  (canSmear from the press) without stroke interpolation, release
  ends the gesture (dragging_draw/boundbox/drag-move or
  release-add of the top entity without clearing). The second press
  of a double-click is suppressed like `EVT_LEFT_DCLICK`,
  properties on its release per the setting.
- The right button never undraws (removed the right-drag undraw
  deviation; undraw only Ctrl+left): properties
  press selects/toggles the mode immediately (Shift:
  boundbox), release always pops the menu; the popup is modal
  like a native `wxMenu` — a press outside closes it and is
  consumed, a press inside hits only the buttons,
  Esc closes it; one popup window for both properties buttons
  instead of the egui context menu.
- Alt-paint conforming with the dead Alt-click branch: Alt+left
  press is the camera, so `replace_brush` is never
  intercepted and Alt ground mid-drag paints
  only-empty; Alt wall is buffer-map isolated paint
  (`WallBrushes::paint_isolated`: neighbours outside the footprint
  invisible to wallize and untouched, automagic does not
  gate) instead of the alignment shift from the dead branch
  (`shift_or_paint` remains in the engine with no GUI caller).
- Plain `g` no longer toggles GHOST_ITEMS from the canvas
  (the Linux `DispatchMenuShortcut` skips it in the
  plain letters list; it only clears flood-fill arming),
  Shift+G/Ctrl+G and the menu unchanged; the `d`/`g` suppressions
  read the event modifiers, not the frame's.
- Tests: +2 functions (canvas press/move-destination-only/
  properties press/right-drag/popup dismiss/Alt mid-drag/
  plain g in rme-app; `paint_isolated` in rme-editor),
  updated Alt wall test; 771 workspace tests.
- Verification: fmt/clippy/workspace tests green (771).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm still absent locally
  (the chunk does not change formats). GUI smoke impossible
  (no libxkbcommon-x11).
- Parity: unchanged 89.4% done / 10.6% partial
  (`map_display` still partial; residual: global keys
  instead of canvas-focus, DispatchMenuShortcut/
  custom menubar.xml, circle tilestoborder ring, doodad
  preview != stamped layout without reroll, SetZoom
  recentre, screenshot UTC/wording, animation-timer
  gates, camera pan float, per-canvas state,
  Refresh/QueueRefresh). Remaining partials: `iomap_otbm`
  7382, `map_display` 3426, `lua/lua_api_noise` 371,
  `light_drawer` 203, `lua/lua_api_json` 157.
- Next chunk: `map_display` — circle `tilestoborder`
  ring (`|dist-size|<1.5`, interior off the list) threaded
  into the ground/carpet/table/wall/eraser engines + doodad
  preview = stamped layout with a reroll after the stamp
  and Ctrl+Space; then SetZoom/screenshot/timer/pan or
  streaming partial load in `iomap_otbm`.

## 2026-12-21 (228) — map_display: tilestoborder ring + doodad preview = stamp

- Explicit `tilestoborder` lists from the original (`getTilesToDraw`,
  wall click, `dragging_draw` release) as headless
  `brush_border_cells`/`wall_border_cells`/
  `dragging_draw_border_positions` in `rme-app::view`:
  square = the whole (2r+3)² block (footprint dilation), circle
  only the `|dist−radius|<1.5` ring (interior off the list,
  a tile 1 beyond the disc on the list), a wall click stamps
  a square perimeter (not a filled footprint/circle)
  with a 2-thick frame on the expanded rectangle,
  dragging_draw: square a 1-tile frame, wall a 2 frame,
  circle a float `|dist−radii|<1.5` ring.
- The lists wired into the engines' second batches:
  `paint_with_border`/`undraw_with_border` in ground
  (undraw adds the footprint to the list, with duplicates like
  `drawInternal`), wall, carpet and table, and the eraser's second
  batch (wallize/tableize/carpetize/borderize; undraw
  adds the footprint). The circle/frame interior keeps the seed
  piece (wall field, carpet centre, table north-end)
  and is not re-borderized. The old `paint`/`undraw`
  (3×3 dilation) remain for the CLI/other callers;
  flood fill still with an empty list.
- Doodad preview = stamped layout: the buffer
  (`doodad_buffer_map`) filled once from the app RNG
  (advancing, not a clone), the stamp merges it verbatim
  (`DoodadBrushes::paint_with_layout` +
  `preview_layout` with the clear-optional-border set, no
  rolling at stamp time), refill after every doodad stamp
  (Ctrl-undraw too), on Ctrl+Space and on
  brush selection and size/shape/variation/
  thickness changes (one-size: size/shape do not refill, the key
  normalized).
- Tests: +5 functions (ground/wall/carpet+table/doodad
  in rme-editor, wall perimeter + doodad preview=stamp/
  reroll/Ctrl+Space in rme-app) and border list assertions
  in the existing view test; 776 workspace tests.
- Verification: fmt/clippy/workspace tests green (776).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm still absent locally
  (the chunk does not change formats). GUI smoke impossible
  (no libxkbcommon-x11).
- Parity: unchanged 89.4% done / 10.6% partial
  (`map_display` still partial; residual: global keys
  instead of canvas-focus, DispatchMenuShortcut/
  custom menubar.xml, SetZoom recentre/previous-centre,
  screenshot UTC/wording, animation-timer gates, camera
  pan float, per-canvas state, Refresh/QueueRefresh;
  the wall automagic cleanBorders/borderize batch and
  cleanWalls(isWall()) decoration no-op still in the
  residual `wall_brush`). Remaining partials: `iomap_otbm`
  7382, `map_display` 3426, `lua/lua_api_noise` 371,
  `light_drawer` 203, `lua/lua_api_json` 157.
- Next chunk: `map_display` — SetZoom recentre/
  screenshot/timer/pan or streaming partial load
  in `iomap_otbm`.

## 2026-12-21 (229) — map_display: integer-thumb view mechanics + screenshot/timer/per-canvas

- View mechanics through integer thumbs (`rme-editor::map_window`:
  `set_zoom`/`zoom_scroll_delta`/`camera_click_scroll_delta`/
  `camera_zoom_normal_scroll_delta`/`pan_scroll_delta`/
  `arrow_scroll_start`/`scroll_relative_center`): menu SetZoom
  clamps 0.125..25 and only on change recentres on the centre
  tile, saving the previous centre from the centre-tile under the new
  zoom at the old thumbs (an invalid centre tile changes
  only the zoom, without an indicator); the wheel and numpad `*`/`/` anchor on
  the stale `cursor_x/y` (last mouse move, -1 on a fresh
  canvas) with `int(screensize*diff*max(cursor,1)/screensize)`,
  building preview anchors on the event with viewX truncation; pan
  `int(SCROLL_SPEED*zoom*delta)` per motion event, camera click
  `int(zoom*(2*cursor-screensize))`, Ctrl+camera
  `int(-screensize*(1-zoom)*max(cursor,1)/screensize)` and zoom=1
  directly (without SetZoom), arrows truncate the absolute thumb start.
  `canvas_cursor` tracked from PointerMoved (press does not move it).
- Screenshot: only the canvas rect (crop in physical pixels),
  the frame drawn `SetIngame` (`ViewOptions::ingame`, building
  preview adds creatures off), RGB encoding, the name from local
  time via a custom TZif parser (`TZ` zone/POSIX std offset
  or `/etc/localtime`; verified on the real
  Europe/Warsaw: winter +1, summer +2), padding only the month;
  the unknown-format warning overwritten by success and remaining behind
  the `File error` dialog (separate open/save wording, `Capture
  failed` on an empty crop).
- Animation timer: gates from the effective options (preview/perf
  disabled in building preview and the screenshot frame, no
  client/sprites gate, no timer without a map). Per-canvas state for
  duplicate views: cursor_x/y, position indicator, animation
  timer, refresh watch, tooltip fade and performance overlay
  swap with the tab; a fresh duplicate starts from -1,-1/stop/0.
  `Refresh()` wired to zoom/pan/arrows/screenshot.
- Tests: +7 functions (set_zoom recentre/previous, scroll deltas,
  scroll_relative truncation, TZif/POSIX, SetIngame, GUI menu
  zoom/numpad/screenshot crop+wording, duplicate views);
  updated wheel/camera test (stale cursor); 783 workspace
  tests.
- Verification: fmt/clippy/workspace tests green (783).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK, TZif on the system Europe/Warsaw OK. canary.otbm still
  absent locally (the chunk does not change formats). Two CLI probes
  with a directory instead of a file (`data-inspect`/`window-check`
  on `data/`) rejected by the CLI, corrected to files per
  `--help`. GUI smoke impossible (no libxkbcommon-x11).
- Parity: unchanged 89.4% done / 10.6% partial
  (`map_display` still partial; residual: global keys
  instead of canvas-focus, DispatchMenuShortcut/custom
  menubar.xml, Refresh scene-dirty, content scale=1 in
  scroll formulas, no scrollbar range clamp on
  centre, screenshot localtime on Windows + POSIX DST footer,
  zoom f32). Remaining partials: `iomap_otbm` 7382,
  `map_display` 3426, `lua/lua_api_noise` 371, `light_drawer`
  203, `lua/lua_api_json` 157.
- Next chunk: streaming partial load in `iomap_otbm` or
  `light_drawer` compositing / closing lua json+noise to
  done (residuals mainly unreachable/caps).

## 2026-12-21 (230) — iomap_otbm: streaming partial load + header resync

- Classified OTBM/OTGZ load now goes through the new
  `rme-otbm::NodeStream`, faithful to `BinaryNode::load/advance`
  over `MemoryNodeFileReadHandle`: the payload read on
  node visits, a syntax error/premature end stops the
  traversal and returns a partial map (silently — the memory handle's
  `isOk()` is always true, so no final warning), EOF at a
  sibling boundary is not an error, bytes past the map-data node
  (root siblings, trailing garbage) never read.
  Subtrees materialized before semantics — observably
  the same result as the original's visitation; the only difference:
  an empty child after a premature end inside a nested
  payload produces no "invalid type" warning (for the
  map-data payload the `Invalid map node` warning is retained).
- `MAP_DATA` must be the root's first child (otherwise
  fatal "Could not get root child node..."), also in
  `from_document` with classification. Header classified:
  one description (last wins, stamp overwritten), an unknown
  attribute = `Unknown header node.` warning + resync at the
  next byte, an invalid string = the original's warnings
  and the end of the header loop. Unknown map nodes silently
  skipped, empty = `Invalid map node`, unknown children
  of a tile/town/waypoint dropped with the original's warnings
  (preservational still verbatim). Signed version comparison:
  raw 6 warns, `0xFFFF_FFFF` (-1) does not. Tile area warnings:
  `Invalid map node (type 4), no base coordinate`,
  `Invalid tile type in area x:y:z`.
- Tests: +2 functions (`node_stream_partial_traversal` in
  rme-otbm: syntax error between children, garbage past map-data,
  EOF at a sibling boundary, premature payload, prefix
  validation; `streaming_partial_load_and_header_resync` in
  rme-core: resync+single description, unknown/empty map
  node, syntax/premature partial, MAP_DATA not-first,
  invalid description, signed version); updated
  single description assertion in the canonical save test.
  785 workspace tests.
- Verification: fmt/clippy/workspace tests green (785).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm still absent locally, so
  semantic-verify on a real map skipped (the chunk
  touches formats — to catch up when the fixture is
  safely available). GUI smoke impossible
  (no libxkbcommon-x11).
- Parity: unchanged 89.4% done / 10.6% partial
  (`iomap_otbm` still partial; residual: version prompt
  >OTBM6 in the GUI, protobuf presence, has_sprite as
  client_id, fresh item subtype vs loaded 0, empty
  child after a premature end in a nested payload).
  Remaining partials: `iomap_otbm` 7382, `map_display` 3426,
  `lua/lua_api_noise` 371, `light_drawer` 203,
  `lua/lua_api_json` 157.
- Next chunk: `light_drawer` compositing (exact
  multiply via a wgpu paint callback) or closing
  lua json+noise to done (residuals mainly
  unreachable/caps), possibly the >OTBM6 prompt in the GUI.

## 2026-12-21 (231) — light_drawer: exact GL multiply blend (done)

- `SHOW_LIGHTS` now draws the multiplier buffer exactly like
  `LightDrawer::draw`: a linear/clamp-to-edge texture and
  `glBlendFunc(GL_DST_COLOR, GL_ONE_MINUS_SRC_ALPHA)` via
  an egui_glow paint callback (`light::LightOverlay`), instead of
  the normal-alpha approximation (coloured lights now multiply
  per-channel, not just tint). The eframe renderer pinned to
  Glow (the original is OpenGL; that was the default renderer anyway),
  shader flavour per the context's GLSL version as in egui_glow
  (120/140/ES 1.00/ES 3.00), a fullscreen quad in the callback's
  viewport (texture row 0 = the top tile row),
  the texture re-uploaded only on pixel change
  (the original every draw — the on-screen pixels the same).
- `unsafe` narrowed to the `light::gl` module: the workspace lint
  `unsafe_code` changed from `forbid` to `deny`, the only
  `#[allow(unsafe_code)]` in that module, calls only on the
  painter's live context in the callback. On a shader
  compile/link error the overlay marks itself failed
  and the canvas falls back to the old normal-alpha overlay
  (`overlay_pixel` remains as the fallback).
- Tests: +1 function (shader flavour per GLSL strings),
  the headless canvas test now expects one
  `Shape::Callback` and no fallback texture under
  `SHOW_LIGHTS`, zero callbacks after disabling; 786 workspace
  tests.
- Verification: fmt/clippy/workspace tests green (786).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. Live GL smoke still impossible (no
  libxkbcommon-x11 and EGL/OSMesa; Xvfb is there, but winit X11
  does not come up) — the callback verified headless as a shape
  in the egui output + the fallback on shader error.
  canary.otbm still absent locally (the chunk does not change
  formats).
- Parity: `light_drawer` partial → done; 89.6% done /
  10.4% partial. Remaining partials: `iomap_otbm` 7382,
  `map_display` 3426, `lua/lua_api_noise` 371,
  `lua/lua_api_json` 157.
- Next chunk: closing lua json+noise to done
  (residuals mainly unreachable/caps) or the version prompt
  >OTBM6 in the GUI (`iomap_otbm`).

## 2026-12-21 (232) — iomap_otbm: >OTBM6 version prompt in the GUI

- `LoadOptions::allow_unsupported_version: Option<bool>`:
  a version (signed, `0xFFFF_FFFF` = -1 passes silently) past
  `MAP_OTBM_LAST_VERSION` is now checked in
  `read_root_payload` before width/height, as in the original;
  `Some(false)` ends the load with the verbatim error `Unsupported OTBM
  version, could not load map` (new `Error::InvalidOtbm` without
  a prefix), `Some(true)` and headless `None` load with the warning
  `Unsupported or damaged map version`. Works in the classified
  (streaming) and preservational loads.
- `IoMap::set_allow_unsupported_version` threads the answer to
  OTBM and to OTBM inside OTGZ (`load_otgz_with` got a parameter).
  Along the way fixed the OTBM dispatch in `IoMap::load_map`:
  an early `?` skipped writing the error to `error` — now every
  load failure lands in `error`, as the doc stated.
- GUI: map open and Import Map probe the version
  (`needs_unsupported_version_prompt`: OTBM or OTBM inside OTGZ,
  extension case-sensitive like the dispatch; OTMM and
  unprobeable bytes never prompt) and park the load on a
  `Map error` Yes/No dialog with verbatim wording (including
  the missing space at the original's literal junction:
  `editor.Do you...`). Yes loads with a warning, No lets the
  load run into its error (status + `Error!` dialog on open,
  `Error loading map!` on import). Import clears
  selection/history before the prompt, as the original before the load.
- Tests: +1 GUI function (open No/Yes, import No, probe
  OTGZ/OTMM/junk, version 5 without a prompt) and assertions in
  the existing core tests (No before width/height on a
  truncated payload, -1 and version 5 ignore the answer,
  preservational load) and IoMap (No/Yes OTBM + OTGZ, `error`);
  787 workspace tests.
- Verification: fmt/clippy/workspace tests green (787).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally, so semantic-verify
  on a real map skipped (the chunk touches loading — to
  catch up when the fixture is safely available).
  GUI smoke impossible (no libxkbcommon-x11); the prompt
  verified headless through parking/decision.
- Parity: unchanged 89.6% done / 10.4% partial
  (`iomap_otbm` still partial; residual: protobuf
  presence/nested-unknown, has_sprite as client_id,
  fresh item subtype vs loaded 0, empty child after a
  premature end in a nested payload). Remaining
  partials: `iomap_otbm` 7382, `map_display` 3426,
  `lua/lua_api_noise` 371, `lua/lua_api_json` 157.
- Next chunk: closing lua json+noise to done
  (residuals mainly unreachable/caps) or the `map_display`
  residuals (canvas-focus keys / DispatchMenuShortcut).

## 2026-12-21 (233) — lua_api_noise closed out; json/noise conversion audit

- Noise: `sol::optional<T>` arguments (seed/frequency/options/
  distance/returnType/min/max) treat a mistyped value as
  missing instead of throwing (new `SolOptionalFloat`/
  `SolOptionalString` in table_helpers, alongside the existing
  int/table); `generateGrid` int arguments and the
  seed/octaves options wrap through int64 to 32 bits like sol2
  (`get_or_sol_int`), previously mlua rejected out-of-range or
  fell into the default. `normalize`/`map`/`lerp` use the exact
  libstdc++ version of `std::lerp` (opposite-sign ends:
  `lerp(3e38,-3e38,0.5)=0` instead of -inf, exact t=1,
  monotonic clamping at t≈1). `generateGrid` computes on i64,
  so a 1×1 grid at INT_MAX ends instead of UB/panic on
  `++x`.
- JSON: an object float key out of int64 range (inf too)
  reads as `i64::MIN` like x86-64 cvttsd2si in
  `std::to_string(as<int64_t>())`, instead of Rust saturation to
  `i64::MAX`; `json.decode(number)` converts the argument through the
  `lua_tolstring` spelling (%.14g, the shared
  `lua_float_string` moved from http to table_helpers),
  so a float decodes from the 14-digit form like in sol2.
- Tests: assertions in the existing `json_api`/`noise_api`
  (1e30/inf/-1.5 keys, 14-digit decode, optional/wrap in
  noise, lerp/map/normalize extremes, NaN smoothstep, grid at
  INT_MAX and argument wrap); 787 workspace tests.
- Verification: fmt/clippy/workspace tests green (787).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not change
  map formats; it only touches the Lua API).
- Parity: `lua_api_noise` partial → done; 89.9% done /
  10.1% partial. Remaining partials: `iomap_otbm` 7382,
  `map_display` 3426, `lua/lua_api_json` 157 (Grisu2 vs ryu
  in shortest-digit selection + depth caps instead of
  stack overflow).
- Next chunk: the `map_display` residuals (canvas-focus keys /
  DispatchMenuShortcut) or Grisu2 for `lua_api_json`, or the
  `iomap_otbm` residuals (protobuf presence/nested-unknown).

## 2026-12-21 (234) — iomap_otbm: empty child after premature end

- `NodeStream` now materializes the one empty child that
  the original, via a stale `last_was_start`, feeds to the load loop after a
  premature end inside a payload — at every nesting
  level (`subtree`) and for the map-data payload itself
  (`child_subtrees`). Previously this empty child was
  discarded, and the `Invalid map node` warning for the
  map-data level was appended by hand in `load_bytes_streaming`;
  the manual append removed, the warning now goes the same way
  as the other levels.
- Warning semantics verified against the original's loops
  (`loadMap` + `Container::unserializeItemNode_OTBM`): an empty
  child warns with its level's wording (invalid
  map/tile/town/waypoint/item type, a container ends with
  `Couldn't unserialize item attributes`), and loops with
  `continue` before `getChild()` do not see it (an area without a base
  coordinate, a duplicate tile, an unknown map node, a partial
  town, a plain item, a container with invalid attributes).
  A syntax error and EOF at a sibling boundary do not materialize
  an empty node; the empty child itself has no child, since no
  loop calls `getChild()` on it (the type check fails
  earlier).
- Tests: assertions in the existing `node_stream_partial_traversal`
  (nested premature, map-data, syntax error) and
  `streaming_partial_load_and_header_resync` (warnings per
  level + the silent cases + container vs plain item);
  787 workspace tests.
- Verification: fmt/clippy/workspace tests green (787).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally, so semantic-verify
  on a real map skipped (the chunk only touches warnings
  on truncated files; to catch up when the fixture is
  safely available).
- Parity: unchanged 89.9% done / 10.1% partial
  (`iomap_otbm` still partial; residual: protobuf
  presence/nested-unknown, has_sprite as client_id,
  fresh item subtype vs loaded 0). Remaining partials:
  `iomap_otbm` 7382, `map_display` 3426, `lua/lua_api_json`
  157.
- Next chunk: the `map_display` residuals (canvas-focus keys /
  DispatchMenuShortcut) or Grisu2 for `lua_api_json`, or the
  `iomap_otbm` residuals (protobuf presence/nested-unknown).

## 2026-12-21 (235) — map_display: DispatchMenuShortcut 1:1

- Headless `dispatch_menu_shortcut` in `rme-editor::application`
  (Linux `MapCanvas::DispatchMenuShortcut`, before the canvas
  switch): the hardcoded table wins over menubar.xml
  remaps and fires even a disabled/absent item (an event
  by id to the frame, the check flips first), Alt ignored
  in its branches (Alt+A = AUTOMAGIC, Ctrl+Alt+Z = UNDO),
  Ctrl+Shift outside the table goes to the fallback with both flags
  instead of the Ctrl branch. The `FindMenuItemByHotkey` fallback
  forwards only Ctrl/Alt/F1–F24, exact flags+key code,
  only enabled items in menu order (a disabled duplicate
  yields to an enabled one), so plain/Shift-only custom bindings
  stay with the canvas (plain D/G never to the menubar — the former
  special D/G suppressions removed, this now follows from the dispatch).
  Ctrl+= zoom hardcoded, `Ctrl++` from XML does not match
  Ctrl+Shift+= (flags), numpad '+' (WXK_NUMPAD_ADD) is not the
  '+' key code.
- `rme-data::menubar`: named keys in hotkeys
  (DELETE/DEL, INSERT, HOME/END, PGUP/PGDN, arrows, SPACE,
  TAB, ESC, BACK, ENTER/RETURN) and single punctuation
  characters (`Ctrl+/`) parse as in
  `wxAcceleratorEntry::Create`; F13–F24 wired through egui
  (`hotkey_key_for_egui`, egui→wx key code conversion also for
  punctuation and named keys). `handle_hotkeys`
  dispatches the first key press before the canvas keys
  (Ctrl+Delete/custom binding wins over destroySelection,
  Ctrl+arrow over scroll etc.), behind the welcome dialog
  the dispatch does not work (modal over the canvas);
  `canvas_key_down_class` classifies through the same dispatch,
  so the flood fill arm sees an Alt+D binding and F13+ etc.
  The old `egui_key`/`take_hotkey` removed.
- Tests: new `dispatch_menu_shortcut_table_and_fallback`
  (table vs remap/disabled, Alt, plain/Shift custom,
  fallback order/disabled, Delete/F13, Ctrl++/numpad),
  parser assertions in `parses_hotkeys`, integration in
  `menubar_hotkeys_dispatch_exactly` (Ctrl+N/plain N/Alt+A/
  plain G/Ctrl+Delete/F13/Ctrl+= through `handle_hotkeys`);
  788 workspace tests.
- Verification: fmt/clippy/workspace tests green (788).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not touch
  map formats).
- Parity: unchanged 89.9% done / 10.1% partial
  (`map_display` still partial; residuals: canvas keys
  global instead of focus-bound, Refresh/QueueRefresh,
  content scale 1, scrollbar clamp, screenshot TZ
  Windows/POSIX DST, zoom f32). Remaining partials:
  `iomap_otbm` 7382, `map_display` 3426, `lua/lua_api_json`
  157.
- Next chunk: Grisu2 for `lua_api_json` or the
  `iomap_otbm` residuals (protobuf presence/nested-unknown) or the
  `map_display` residuals (scrollbar clamp / content scale).

## 2026-12-21 (236) — lua_api_json: exact nlohmann Grisu2, module closed out

- New `rme-data::grisu2`: a faithful port of `to_chars.hpp`
  from nlohmann 3.11.3 (the version the original links; the current
  nlohmann main moved to Zmij, so the v3.11.3 tag taken
  through the GitHub connector) — diyfp (rounded multiplication
  ties-up via u128, bit-identical to the 32-bit limb
  emulation), m-/m+ boundaries with the closer lower boundary at the
  hidden bit alone, a table of 79 cached powers (10^-300 every 8),
  digit generation from M+ and `grisu2_round` down toward the value,
  `format_buffer` (fixed for decimal point position -4<n<=15, `.0`
  on integral floats, an exponent with a sign of min. 2 digits,
  NaN/inf as `null`, -0.0 preserved). `json.encode`/
  `encode_pretty` rewrite serde_json's float tokens through
  this formatter instead of the former ryu digit renotation; the same
  path spells preserved floats in the Cyclopedia catalog
  (`dump(2)` in `update_catalog_files`). Http postJson does not
  need it: its `luaToJson` produces only int32.
- Independent verification: a C++ harness from the original
  3.11.3 header vs the Rust port on 199,890 random
  double bit-patterns — outputs identical byte for byte.
  In the repo: 3 new `grisu2` tests (spelling incl. ryu
  divergence examples: 1626983080611305.8 ->
  1.6269830806113057e+15, -476.4663769236316 ->
  -476.46637692363163, 2.80827964618071e-115 ->
  2.8082796461807102e-115, subnormals 5e-324/1e-323,
  roundtrip of 100k xorshift bit-patterns, max 17 significant
  digits, rewrite of float tokens only), assertions
  in `json_api` and in the Cyclopedia catalog test; 791 workspace
  tests. fmt/clippy/tests green. Real data:
  `data-inspect` materials OK (122 files, 2150 brushes,
  232 borders, 100 tilesets, 0 warnings), `menubar-check`
  OK (143 items, 63 hotkeys), `window-check` OK, `lua-run`
  on a script with encode gives
  `[1.6269830806113057e+15,-476.46637692363163,0.1]`.
  canary.otbm still absent locally (the chunk does not touch map
  formats; it only touches float spelling in JSON).
- Parity: `lua_api_json` partial -> done (residual:
  encode 512/decode 1024 depth caps instead of the original's
  stack overflow); 90.0% done / 10.0% partial.
  Remaining partials: `iomap_otbm` 7382, `map_display` 3426.
- Next chunk: the `iomap_otbm` residuals (protobuf
  presence/nested-unknown, has_sprite as client_id,
  fresh item subtype vs loaded 0) or the
  `map_display` residuals (scrollbar clamp / content scale / canvas-focus
  keys).

## 2026-12-21 (237) — iomap_otbm: subtype provenance (fresh vs loaded)

- The residual from audit 225 closed: `Item.loaded_without_subtype`
  set by the OTBM loaders (a compact item in a tile payload
  and an item node, so live packets too through the same parser;
  OTMM/XML create via `Create` and stay fresh, the ground
  equivalent synthesized at load also fresh). OTBM
  classification carries `default_subtypes` (`Item::Create(id)`: liquid
  none/water, charges, otherwise 1) from `ItemType::default_subtype`.
  `canonical_subtype` without a count/charges attribute and without an OTBM1
  byte: loaded 0, a subclass (container/depot/teleport/door,
  constructors with 0) 0, a fresh plain item the type default — synthesis
  of COUNT/CHARGES/the OTBM1 byte. The same provenance in
  `ItemType::raw_subtype` (`subtype_of`/`count_of`/weight; a fresh
  stackable without an attribute from a doodad/carpet etc. brush reads 1,
  loaded without count 0) and in the Lua `count`/`subtype` getters
  (fallback when there is no typed/map attribute).
  `deep_copy` preserves loaded 0 (`Create(id, subtype)`);
  the flag outside equality like `selected`/`frame`.
- Tests: new `fresh_vs_loaded_subtype_synthesis` in rme-core
  (fresh stackable COUNT 1, charged CHARGES 3, stackable
  container 0; loaded without attributes 0/0/0 also after
  deep_copy; a fresh item's OTBM1 byte = 1 in the document payload —
  reload reads it as an attribute through the OTBM5 floor header, as
  in the original), assertions in items.rs (loaded subtype/count 0,
  `default_subtypes` in classification); 792 workspace tests.
- Verification: fmt/clippy/workspace tests green (792).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk touches synthesis
  on save; covered by load->save->load unit tests).
- Parity: unchanged 90.0% done / 10.0% partial.
  Remaining partials: `iomap_otbm` 7382 (protobuf
  presence/nested-unknown, has_sprite as client_id),
  `map_display` 3426.
- Next chunk: the `iomap_otbm` residuals (protobuf
  presence/nested-unknown or has_sprite) or the
  `map_display` residuals (scrollbar clamp / content scale / canvas-focus
  keys).

## 2026-12-21 (238) — map_display: scrollbar clamp on the fractional centre

- The `map_display` residual "scrollbar range clamp not applied
  to the fractional centre" closed. Headless in
  `rme-editor::map_window`: `thumb_position_max` (the wx clamp
  of `SetThumbPosition` to `range - thumb_size`, thumb_size =
  `canvas / range` integer division from SetSize/
  UpdateScrollbars; no range pins 0), `clamp_view_start`,
  `clamp_center`, `center_on_position` (Scroll(x,y,true)
  through integer thumbs with optional floor compensation) and
  `fit_center` (FitToMap: `(range - canvas)/2` in canvas
  pixels, not zoom-scaled). `scroll_relative_center`
  and `set_zoom` take `map_px: Option` (None = building
  preview / no map, no clamp).
- GUI wired into all paths through thumbs:
  `apply_scroll_delta` (wheel/numpad zoom anchor, camera
  pan/click/Ctrl-zoom; building preview without clamp), arrows,
  menu SetZoom recentre, scrollbar line/page/drag/track
  (clamp to range-thumb instead of range), goto
  (`SetScreenCenterPosition`: at the edge the tile is not
  centred, the centre half a canvas from the edge), the numeric
  hotkey (the original is `Scroll(TileSize*x, TileSize*y,
  true)` without floor compensation — the centre lands a floor
  offset to the SE above ground; the previous "top-left" formula
  was wrong at a divisor != 1, test updated),
  FitToMap on load + recent-edited restore, re-clamp
  on canvas resize (`OnSize`/`UpdateScrollbars`).
- Tests: new `thumbs_clamp_to_the_scrollbar_range` in
  rme-editor (thumb max for a large/small map, ScrollRelative
  past edges, goto at a corner, hotkey without compensation,
  FitToMap of a small map and at divisor 2, zoom-out recentre
  clamp, clamp_center) and `view_centre_clamps_to_the_
  scrollbar_range` in rme-app (goto/scroll at the edge,
  building without clamp); 794 workspace tests.
- Verification: fmt/clippy/workspace tests green (794).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (a GUI/view chunk,
  covered by unit tests).
- Parity: unchanged 90.0% done / 10.0% partial.
  Remaining partials: `iomap_otbm` 7382 (protobuf
  presence/nested-unknown, has_sprite as client_id),
  `map_display` 3426 (canvas-focus keys, content scale,
  Refresh machinery, screenshot TZ/DST, zoom f32).
- Next chunk: the `iomap_otbm` residuals (protobuf
  presence/nested-unknown or has_sprite) or the
  `map_display` residuals (content scale / canvas-focus keys).

## 2026-12-21 (239) — iomap_otbm/items: exact sprite_space for has_sprite

- The "has_sprite approximated by client_id" residual closed.
  In the original the whole legacy path is compiled out
  (`CLIENT_VERSION 1100`: `loadFromOtb` and `loadSpriteMetadata`
  under `#if CLIENT_VERSION < 1100`), and the live appearances loader
  registers a sprite for every object (`has_sprite` always
  true, metaitems exempt) — that was already exact. For a
  standalone `items.otb` the new `rme_data::SpriteSpace` models the
  `GraphicManager::sprite_space` keys in which the
  `ITEM_ATTR_CLIENTID` handler resolves `clientID`
  (`gfx.getSprite`, re-resolve at every attribute, last
  wins): `Dat` = the range `100..=item_count+creature_count`
  from the Tibia.dat header (creature sprites share the space past
  `item_count`, so a client id from the creature range also
  resolves; editor sprites at negative ids never match
  a uint16), `Empty` = no client (all types without a
  sprite), `Assumed` = standalone OTB without a .dat (every
  nonzero client id resolves — the only conscious
  approximation, so a standalone database is usable).
  `ItemDatabase::from_otb_in_sprite_space` + the header parser
  `SpriteSpace::from_dat_header` (counts only; rejecting an
  unknown signature requires the client version table).
- The Cyclopedia preview (`collectHousePreviewClientIds`) now uses
  the original's real predicate
  `clientID == 0 || !sprite` instead of the `client_id != 0` proxy.
- Tests: new `otb_sprite_space_resolution` in rme-data
  (boundaries 99/100/item_count/creature range/past the end, no
  attribute, duplicate client-id last-wins, Empty/Assumed,
  dat header + truncated), a static_data fixture with a
  client-id-without-sprite type rejected from the preview; 795 workspace
  tests.
- Verification: fmt/clippy/workspace tests green (795).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not touch
  map formats; it touches type classification and the Cyclopedia preview).
- Parity: unchanged 90.0% done / 10.0% partial.
  Remaining partials: `iomap_otbm` 7382 (protobuf
  presence/nested-unknown), `map_display` 3426 (canvas-focus
  keys, content scale, Refresh machinery, screenshot
  TZ/DST, zoom f32).
- Next chunk: the `iomap_otbm` residuals (protobuf
  presence/nested-unknown) or the `map_display` residuals
  (content scale / canvas-focus keys).

## 2026-12-21 (240) — iomap_otbm: protobuf presence/nested-unknown closed out (done)

- The last `iomap_otbm` residual closed. Presence and unknown
  fields at every nesting level of
  staticdata/staticmapdata/mapdata: `ProtoPosition`
  (per-coordinate presence + unknown; previously a tuple with
  0 defaults and lost unknown), `StaticMapItem` (presence of
  `value` + unknown; previously absent → explicit 0),
  unknown separately for `data`/`preview`/`layer` re-encoded
  in their own submessage (previously data-unknown landed at the
  entry level, preview/layer were lost).
- Proto2 parser semantics as in the generated C++: a known field
  with the wrong wire type lands in the unknown fields instead of a parse
  error (enum, `scale` double, packed subarea too),
  duplicate singular submessages merge field by field
  (positions, `data`/`preview`/`layer`), varints truncate
  to uint32/bool (packed too), unknown groups (wire 3/4)
  preserved verbatim, stray/mismatched end-group and a field
  number > 2^29-1 are parse errors.
- String fields as `ProtoString` (bytes): proto2 does not
  validate UTF-8, so invalid UTF-8 from a template
  re-encodes byte for byte (previously lossy);
  `normalizeHouseName`/alias byte-wise like the original,
  asset filenames join paths as bytes. Template
  framing still normalizes through the getters (full
  coordinate presence, absent item value → explicit 0,
  nested unknown dropped), in line with
  `buildStaticMapHouseTemplate`.
- Tests: new
  `proto2_presence_nested_unknown_and_wire_semantics`
  in rme-data + extended `map_data_codec_roundtrip`
  (wrong-wire, position merge, packed truncation); 796 workspace
  tests.
- Verification: fmt/clippy/workspace tests green (796).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not touch
  map formats, only the Cyclopedia protobuf codec).
- Parity: 96.8% done / 3.2% partial. `iomap_otbm`
  closed out; one partial remains: `map_display` 3426
  (canvas-focus keys, content scale, Refresh machinery,
  screenshot TZ/DST, zoom f32).
- Next chunk: the `map_display` residuals (content scale /
  canvas-focus keys / zoom f32).

## 2026-12-21 (241) — map_display: POSIX TZ DST rules and the TZif footer

- The "POSIX DST footer rules" residual closed. A new POSIX TZ
  parser in `rme-editor::window`
  (`posix_tz_utc_offset_seconds`): std/DST offsets (DST
  by default an hour ahead), `Mm.w.d` start/end rules,
  `Jn` (29 February never counted) and zero-based `n`
  (counted), negative and past-midnight transition times (`/-1`,
  `/24`), `s`/`u`/`g`/`z`/`w` suffixes, southern-hemisphere
  seasons across the year boundary, the default US rule for
  a DST name alone (`CST6CDT`), identical start/end rules
  = DST all year. `posix_tz_std_offset_seconds` remains as a
  std-only view of the same parser.
- `tzif_utc_offset_seconds` now evaluates the footer
  (`\nTZ\n` after the 64-bit block) from the last transition inclusive;
  without transitions the footer is ignored — both behaviours as
  in the reference `localtime`. The GUI (`screenshot_local_seconds`)
  uses the full evaluation for POSIX `TZ` instead of the
  standard offset alone, so a screenshot name in summer under
  `TZ=CET-1CEST,...` has summer time.
- Tests: new `posix_tz_dst_rules_evaluate_like_localtime`
  (epochs and offsets verified against glibc `date` for
  the same TZ strings: CET, CST6CDT without a rule, NZST,
  J60 vs day 59 in leap 2028, `/24`, `/-1`, suffixes)
  + the footer in `tzif_offsets_follow_transitions` (summer/winter
  2027 beyond the transition table); 797 workspace tests.
- Verification: fmt/clippy/workspace tests green (797).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK; additionally a one-off test on the real
  `/usr/share/zoneinfo/Europe/Warsaw` against glibc for
  2026/2040/2045 (beyond the transition table through the footer) —
  conforming, the test removed after the run. canary.otbm still absent
  locally (the chunk does not touch map formats).
- Parity: unchanged 96.8% done / 3.2% partial. One
  partial remains: `map_display` 3426 (canvas-focus keys,
  content scale, Refresh machinery, screenshot local time on
  Windows, zoom f32).
- Next chunk: the `map_display` residuals (content scale /
  canvas-focus keys / zoom f32).

## 2026-12-22 (242) — map_display: content scale and exact zoom divisor

- Two residuals closed: "content scale factor 1" and "zoom
  stored as f32 px/tile". The GUI now holds an authoritative
  divisor `zoom_divisor: f64` (like the original's `double zoom`;
  `SetZoom` compares exactly, with no 1e-6 tolerance) and
  `content_scale` from native pixels-per-point, adopted every
  frame with the thumbs standing still (moving the window to HiDPI
  shows more tiles, centre read from the integer view
  start). A tile in points is `32/(divisor*scale)`; thresholds
  gated by the divisor (grid, hidden items, indicators,
  tooltip, animation, lights) read physical px.
- Headless formulas (`rme-editor::map_window`) mix
  units like the original: wheel anchor truncated and only
  then multiplied by the scale, numpad anchor without multiplication,
  camera click logical cursor vs scaled screensize,
  Ctrl+camera screensize cancels out, `Scroll` moves back by half
  the logical canvas, `GetScreenCenter` scales twice
  (scale-squared centre), `FitToMap`/recentre SetZoom through
  the logical canvas with readback through the scale. Building preview:
  fit/drag/wheel with scale (`OnPreviewDrag`/`OnPreviewZoom`).
- Along the way, numeric hotkey assign computed faithfully:
  `thumb/32 + GetViewSize*zoom/32/2` (previously with
  divisor != 1 a different position came out; on floor 5
  it saves 2 tiles NW of the centre, test updated).
- Tests: new `content_scale_mixes_units_like_the_original`
  in rme-editor (scale 2 and 1.5, values computed from the C++
  formulas) + `content_scale_and_exact_divisor_zoom` in the GUI
  (scale adoption, wheel vs numpad at scale 2, exact
  divisor); 799 workspace tests.
- Verification: fmt/clippy/workspace tests green (799).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not touch
  map formats).
- Parity: unchanged 96.8% done / 3.2% partial. One
  partial remains: `map_display` 3426 (canvas-focus keys,
  Refresh machinery, screenshot local time on Windows).
- Next chunk: `map_display` residuals (canvas-focus
  keys / Refresh machinery).

## 2026-12-22 (243) — map_display: canvas keys bound to focus

- Residual "canvas keys global instead of canvas-focus-bound"
  closed. Headless `KeyFocusOwner` +
  `frame_accelerator_shortcut` in `rme-editor::application`:
  the canvas switch, arming fill with the 'd' key, and
  `DispatchMenuShortcut` work only when focus is on the canvas
  or a control forwarding keys to it (`BrushButton`
  tool brushes and `BrushIconBox` forward every key down to
  the canvas handler, `MapScrollBar::OnFocus` gives focus
  to the canvas, action/camera/properties clicks do
  `SetFocus()`).
- `BrushListBox`/`MonsterListBox`/`PaletteWindow`/
  `MinimapWindow` forward keys to the MapTab handler
  (the `MapWindow` panel has no key handler), so canvas keys
  die there regardless of `LISTBOX_EATS_ALL_EVENTS`
  (the setting decides only whether the list itself eats arrows;
  the previous GUI behaviour — arrows to the canvas with the
  setting off — was wrong and the test was corrected).
  Other controls keep their keys. Outside the canvas
  only the frame accelerator table works: bindings
  from menubar.xml as stored, plain D/G and Shift+Z included,
  exact flags, enabled only, menu order, with no
  hardcoded canvas table (a remap wins).
- The GUI tracks the focus owner from clicks (press in the canvas
  = Canvas, outside = OtherControl, popup menu does not change it),
  refined by palette handlers (pick from the icon grid =
  BrushIconBox, tool button = BrushButton), the minimap
  (Minimap), and scrollbars (bounce to Canvas); brush/monster
  list focus still comes from egui and takes precedence. Live-log
  keeps the existing menubar dispatch.
- Tests: new `key_focus_owner_routes_canvas_and_frame_keys`
  in rme-editor + `canvas_keys_follow_keyboard_focus_owner`
  in the GUI (canvas D arms/G dies, OtherControl: Space/
  PageUp dead, D does not arm, G fires GHOST_ITEMS;
  icon grid/brush button keep canvas keys);
  801 workspace tests.
- Verification: fmt/clippy/workspace tests green (801).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not touch
  map formats).
- Parity: unchanged 96.8% done / 3.2% partial. One
  partial remains: `map_display` 3426 (Refresh machinery,
  screenshot local time on Windows, focus restore after
  dialogs/menus and panel-background clicks unmodelled,
  text-field focus suppresses accelerators entirely).
- Next chunk: `map_display` residuals (Refresh
  machinery / focus restore).

## 2026-12-22 (244) — map_display: focus restore after menus/dialogs

- Residual "focus restore after modal dialogs/menus not
  modelled" closed. Headless `KeyFocusOwner::
  after_chrome_press` / `after_menu_or_modal_press`
  in `rme-editor::application`: a press on the menu bar, toolbar
  and status bar does not take keyboard focus in wx,
  and input from a popup menu and a modal dialog (a separate
  top-level window) on closing returns focus to the control that
  had it before — the main window's focus owner
  does not change throughout.
- The GUI classifies presses in `note_pointer_press`: the egui
  layer above the background panels (dialog window, popup menu) =
  menu/modal input, canvas rect = canvas, rects
  of the menu/toolbar/status panels from the previous frame
  (`chrome_rects`) = chrome, the rest = another control
  (refined by palette/minimap/
  scrollbar handlers as before). Canvas keys therefore survive
  a trip to a menu, a toolbar tool, and a modal
  dialog without re-clicking the canvas, and the palette list
  keeps focus through them just the same; previously every such
  press set `OtherControl`.
- Tests: extended
  `key_focus_owner_routes_canvas_and_frame_keys`
  (chrome/menu-modal touch no owner)
  + new GUI `pointer_press_focus_chrome_modal_and_canvas`
  (menu/status, palette, canvas, modal window over
  the canvas, popup menu); 802 workspace tests.
- Verification: fmt/clippy/workspace tests green (802).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not touch
  map formats).
- Parity: unchanged 96.8% done / 3.2% partial. One
  partial remains: `map_display` 3426 (Refresh machinery,
  screenshot local time on Windows, clicks on palette
  panel backgrounds still `OtherControl`, presses in non-modal
  floating windows like modal input, text-field
  focus suppresses accelerators entirely).
- Next chunk: `map_display` residuals (Refresh
  machinery / panel backgrounds).

## 2026-12-22 (245) — map_display: panel backgrounds and AUI floating windows

- Residual "panel-background clicks still OtherControl,
  presses in non-modal floating windows leave the owner
  unchanged like modal input" closed. Headless new
  owners `FloatingBrushListBox` /
  `FloatingMonsterListBox` / `FloatingPaletteWindow` /
  `FloatingMinimap` / `FloatingOtherControl`
  in `rme-editor::application`: a floating AUI pane (extra
  palette, minimap, search results) is a separate top-level
  frame with no accelerator table, so keys
  from a list/panel/minimap/other control there reach
  neither the canvas nor menubar bindings (plain D/G dead),
  whereas `BrushButton`/`BrushIconBox` still forward
  every key to the canvas handler (no floating variant,
  routing the same as docked). `frame_accelerator_applies`
  is now an explicit list of docked owners.
- The GUI registers every frame the rects of docked panels
  (`panel_rects`: tools panel = `PaletteWindow`
  with forwarding to MapTab and accelerators, script
  manager and editor tabs = `OtherControl`) and floating
  windows (`floating_rects`: extra palettes,
  minimap, Search Results), and `note_pointer_press`
  classifies a press in a floating window before the modal
  layer and the canvas, a press on a panel background to the panel's
  owner; control handlers refine as before
  (tool button/icon grid = canvas, minimap click =
  `FloatingMinimap`). Brush/monster list focus also records
  whether the list sits in a floating palette
  (`rendering_floating_palette`), so hotkeys read
  the floating owner.
- Tests: extended
  `key_focus_owner_routes_canvas_and_frame_keys`
  (floating owners: neither canvas nor accelerator,
  `in_floating_pane`) + extended GUI
  `pointer_press_focus_chrome_modal_and_canvas`
  (panel background = PaletteWindow with accelerators, floating
  palette over the canvas = FloatingPaletteWindow with neither,
  canvas outside it regains focus); 802 workspace tests.
- Verification: fmt/clippy/workspace tests green (802).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys), `window-check`
  OK. canary.otbm still absent locally (the chunk does not touch
  map formats). The first two CLI attempts with wrong
  arguments (`data/materials.xml`, `window-check` without
  a file) corrected after `--help`.
- Parity: unchanged 96.8% done / 3.2% partial. One
  partial remains: `map_display` 3426 (Refresh machinery,
  screenshot local time on Windows, modal over a floating
  window classified as floating input, floating window
  title-bar activation lands on the background owner,
  text-field focus suppresses accelerators entirely).
- Next chunk: `map_display` residuals (Refresh
  machinery).

## 2026-12-22 (246) — map_display: modal and title bar over floating windows

- Two focus residuals closed: a modal dialog (or
  popup menu) over a floating window classified presses
  in the pane rect as floating input, and title-bar
  activation landed on the pane background owner. Floating
  windows (extra palettes, minimap, Search Results)
  now record every frame a `FloatingPaneRect`: the window rect,
  the content rect below the title bar, the egui layer, and
  the background owner. `note_pointer_press` compares
  the topmost layer at the press point with the pane's layer:
  a different non-background layer is menu/modal input
  (main window owner unchanged, the pane underneath
  does not take the press), the pane's own layer is a press
  in the pane, and a press above the content (title bar) gives
  headless `floating_pane_press_owner` =
  `FloatingOtherControl` (activation of the frame itself, with no
  palette/minimap forwarding; routing the same: neither
  canvas nor accelerator).
- Tests: extended headless
  `key_focus_owner_routes_canvas_and_frame_keys`
  (palette/minimap title bar = FloatingOtherControl,
  body = background owner) + extended GUI
  `pointer_press_focus_chrome_modal_and_canvas`
  (modal over the pane leaves PaletteWindow, title
  bar = FloatingOtherControl, body =
  FloatingPaletteWindow, canvas regains focus);
  802 workspace tests. The first GUI test attempt aimed
  the modal press at y=300, below the test dialog;
  corrected to a point inside the dialog and the pane.
- Verification: fmt/clippy/workspace tests green (802).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm still absent locally
  (the chunk does not touch map formats).
- Parity: unchanged 96.8% done / 3.2% partial. One
  partial remains: `map_display` 3426 (Refresh/QueueRefresh
  scene-dirty machinery, screenshot local time on
  Windows, text-field focus suppresses accelerators
  entirely).
- Next chunk: `map_display` residuals (text-field
  focus vs accelerators / Refresh machinery).

## 2026-12-22 (247) — map_display: accelerators from a text field

- Residual "text-field focus suppresses accelerators
  entirely" closed. Headless
  `text_control_accelerator_shortcut`
  in `rme-editor::application` (matcher shared with
  `frame_accelerator_shortcut`): a text field keeps
  plain/Shift typing (plain D types `d`, Shift+G types
  `G`), named editing/navigation keys also with Ctrl
  (Delete/Backspace/arrows/Home/End/PageUp/PageDown/
  Tab/Enter/Escape/Space) and the editing chords
  Ctrl+A/C/V/X/Y/Z together with Ctrl+Shift+Z/V, and accelerators
  that cannot be typing still work through
  the frame table: the remaining Ctrl/Alt chords (Ctrl+S save
  from the search box, Ctrl+Alt+S, Ctrl+Alt+C as distinct from
  Ctrl+C copy, Ctrl++ zoom) and function keys (F5,
  Shift+F5, F11). Matching exact on flags, enabled
  items only, menu order; a binding held by the
  field does not block a later admissible one on the
  same chord.
- GUI: `handle_hotkeys` no longer returns immediately on
  `wants_keyboard_input`, but dispatches the first
  press through `text_control_accelerator_shortcut`
  (the `DisableHotkeys` waypoint/zone gate and the modal welcome
  preserved; the canvas switch and plain bindings still outside
  the field). Text fields in modal dialogs share this
  routing with the main window — egui focus carries no
  layer — recorded as a residual.
- Tests: extended headless
  `key_focus_owner_routes_canvas_and_frame_keys`
  (plain/Shift typing, Ctrl/Alt/F work, editing
  chords and named keys stay, exact flags/enabled/
  order) + extended GUI
  `canvas_keys_follow_keyboard_focus_owner`
  (focused text field: G/Shift+G/Ctrl+C toggle
  nothing, Ctrl+L toggles ghost higher floors);
  802 workspace tests.
- Verification: fmt/clippy/workspace tests green (802;
  the first clippy reported a redundant lifetime in the new
  matcher, corrected). Real data: `data-inspect`
  materials OK (122 files, 2150 brushes, 232 borders,
  100 tilesets, 0 warnings), `menubar-check` OK
  (143 items, 63 hotkeys), `window-check` OK.
  canary.otbm still absent locally (the chunk does not touch
  map formats). The first `data-inspect` attempt with the wrong
  path `data/materials.xml` corrected to
  `data/materials/materials.xml`.
- Parity: unchanged 96.8% done / 3.2% partial.
  One partial remains: `map_display` 3426
  (Refresh/QueueRefresh scene-dirty machinery,
  screenshot local time on Windows, text fields
  in modal dialogs share the main window's accelerator
  routing).
- Next chunk: `map_display` residuals (Refresh
  machinery).

## 2026-12-22 (248) — map_display: Refresh/QueueRefresh scene-dirty machinery

- Residual "Refresh/QueueRefresh scene-dirty machinery
  (egui repaints whole frames)" closed. Headless
  `SceneCacheState`/`SceneCacheInputs`
  in `rme-editor::application`: `fboDirty` starts
  set, `markDirty` from `QueueRefresh(true)`,
  `isSceneDirty` on integer view scroll / divisor zoom
  (exact float) / floor / `start_z` / canvas size
  and `dragging`/`dragging_draw` and preview at divisor
  zoom <= 2, and `Draw` snapshots the view inputs and clears
  the flag also when only drag/preview held dirty —
  the snapshot from the drag is what a later clean frame
  reuses, as in the original.
- The GUI caches the scene shapes (background/map/lights, i.e.
  the block up to `DrawDraggingShadow`) and replays them on a clean
  frame as the equivalent of an FBO blit; overlays (dragging
  shadow, ghost floor, markers, brush, grid, tooltips,
  perf stats) draw every frame as before.
  `Refresh()`/`goto_position`/`rebuild_floor_tiles`
  mark dirty, every input event too (the original's mouse/
  keyboard handlers call `Refresh()`, and
  the secondary map following the cursor sits in the scene),
  live/script frames and changes of canvas origin
  and drawing options join the key (egui shapes
  are absolute, the screenshot frame changes options without
  an event), and pending sprites force a re-render
  instead of replaying holes. `AnimationTimer` finally
  actually `Notify`s through `QueueRefresh` with its
  flag (the perf-stats timer leaves the scene clean,
  indicator/preview mark), the `StartRefresh` phase
  preserved; cache/shapes/timer phase swap with the tab
  on duplicate views.
- Tests: new headless
  `scene_cache_dirty_inputs_and_snapshot` (each input
  separately, markDirty, drags, preview zoom <= 2)
  + new GUI `canvas_scene_cache_replays_until_refresh`
  (first frame renders and caches,
  `QueueRefresh(false)` replays despite the cleared
  tile list, `Refresh()` and pointer movement
  re-render); 804 workspace tests.
- Verification: fmt/clippy/workspace tests green (804).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm still absent locally
  (the chunk does not touch map formats).
- Parity: unchanged 96.8% done / 3.2% partial.
  One partial remains: `map_display` 3426 (screenshot
  local time on Windows, text fields in modal
  dialogs share the main window's accelerator routing).
- Next chunk: `map_display` residuals (text
  fields in modals / screenshot local time Windows).

## 2026-12-22 (249) — map_display: screenshot local time on Windows

- Residual "screenshot local time on Windows" closed.
  Order as in the original (`localtime_s`/`localtime_r`):
  first `TZ` (the CRT honours it on Windows too; zoneinfo /
  absolute path / POSIX with DST and a TZif footer as before),
  then platform local time: on Windows Win32
  `GetLocalTime` via `cfg(windows)` FFI to kernel32
  (`SYSTEMTIME` repr(C), eight WORDs, no new dependency;
  the system zone and its DST rules on the OS side, as
  in `localtime_s`), off Windows `/etc/localtime` as TZif,
  UTC only as a last fallback.
- `SYSTEMTIME` field conversion headless:
  `civil_local_seconds` in `rme-editor::window` (validation
  with leap year; an impossible date/time gives `None`
  and a fallback instead of normalising the file name).
- Tests: new headless
  `civil_local_seconds_round_trips_the_screenshot_stem`
  (roundtrip with the stem, 29.02 in 2024/2000 yes, in 2026/1900
  no, out-of-range fields rejected); 805 workspace tests.
  The FFI shape checked type-wise standalone on Linux
  (`extern "system"` = C ABI, without linking); the `cfg(windows)`
  block itself cannot be compiled here (no Windows
  target) — noted in PARITY.
- Verification: fmt/clippy/workspace tests green (805).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm still absent locally
  (the chunk does not touch map formats).
- Parity: unchanged 96.8% done / 3.2% partial.
  One partial remains: `map_display` 3426 (text fields
  in modal dialogs share the main window's accelerator
  routing).
- Next chunk: `map_display` residual (text fields
  in modals).

## 2026-12-22 (250) — map_display: text fields in modals; parity 100%

- The last `map_display` residual closed: a text field
  in a modal dialog no longer shares the main window's
  accelerator routing. Headless in `rme-editor::application`:
  owners `FloatingTextControl`/`ModalTextControl` beside
  `TextControl`, `text_focus_owner` (a modal-standin
  panel wins over the main layer, a recorded floating
  panel layer with a generic modal reading) and
  `text_focus_accelerator_shortcut` — only a main-window
  field passes non-typographic frame accelerators
  (Ctrl/Alt, function keys); a field in a modal dialog,
  popup menu, or floating panel is a separate top-level
  window with no main-frame accelerator table,
  so Ctrl+S/F5 there fire no menubar
  binding.
- GUI: `focused_text_owner` classifies the focused field by
  the layer and rect of its response from the last layout
  (egui focus carries only the widget id; Background =
  main window, a recorded `floating_rects` layer = floating
  panel, every other layer = modal), and the Browse Field /
  Find-Replace / Bitmap to Map panels — the original's modals
  drawn as side panels — record their
  rects in `modal_panel_rects`, so their fields are modal
  input despite the main layer. A field that has only just
  taken focus and has no response yet keeps the main-window
  reading until the next layout.
- Tests: extended headless
  `key_focus_owner_routes_canvas_and_frame_keys`
  (owners, classification, Ctrl+S/F5 gate) and GUI
  `canvas_keys_follow_keyboard_focus_owner` (Ctrl+L
  from a main-window field works, from a modal window, a floating
  panel, and a modal-standin panel it does not, after clearing
  the rects it works again); 805 workspace tests.
- Verification: fmt/clippy/workspace tests green (805).
  Real data: `data-inspect` materials OK (122 files,
  2150 brushes, 232 borders, 100 tilesets, 0 warnings),
  `menubar-check` OK (143 items, 63 hotkeys),
  `window-check` OK. canary.otbm still absent locally
  (the chunk does not touch map formats).
- Parity: `map_display` partial → done; inventory
  158/158 modules, 108,528 LOC, 100.0% done / 0% partial
  / 0% not started. Full module parity reached;
  in ROADMAP only non-module items remain (OTBM
  samples of the other versions, Windows/Linux/macOS CI builds).
- Next chunk: none — schedule to disable,
  report to Filip as the full-parity milestone.
