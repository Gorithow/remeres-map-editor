use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use rme_core::otmm::is_otmm_path;
use rme_core::{ConfigKey, Map, Settings};
use rme_otbm::Document;

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    if args
        .first()
        .is_some_and(|command| command == "minimap-export")
    {
        return minimap_export(&args[1..]);
    }
    if args
        .first()
        .is_some_and(|command| command == "creature-import-check")
    {
        return creature_import_check(&args[1..]);
    }
    match args.as_slice() {
        [command, input] if command == "inspect" => inspect(Path::new(input)),
        [command, input] if command == "verify" => verify(Path::new(input)),
        [command, input] if command == "semantic-verify" => semantic_verify(Path::new(input)),
        [command, input] if command == "data-inspect" => data_inspect(Path::new(input)),
        [command, input] if command == "assets-inspect" => assets_inspect(Path::new(input)),
        [command, input] if command == "ground-check" => {
            ground_check(Path::new(input), None, None)
        }
        [command, input, brush] if command == "ground-check" => {
            ground_check(Path::new(input), Some(brush), None)
        }
        [command, input, brush, surround] if command == "ground-check" => {
            ground_check(Path::new(input), Some(brush), Some(surround))
        }
        [command, input] if command == "bitmap-check" => {
            bitmap_check(Path::new(input), None, None)
        }
        [command, input, brush] if command == "bitmap-check" => {
            bitmap_check(Path::new(input), Some(brush), None)
        }
        [command, input, brush, surround] if command == "bitmap-check" => {
            bitmap_check(Path::new(input), Some(brush), Some(surround))
        }
        [command, image, materials] if command == "bitmap-image-check" => {
            bitmap_image_check(Path::new(image), Path::new(materials), None)
        }
        [command, image, materials, brush] if command == "bitmap-image-check" => {
            bitmap_image_check(Path::new(image), Path::new(materials), Some(brush))
        }
        [command, input, map] if command == "borderize-check" => {
            borderize_check(Path::new(input), Path::new(map))
        }
        [command, input, map] if command == "border-ops-check" => {
            border_ops_check(Path::new(input), Path::new(map))
        }
        [command, input] if command == "wall-check" => wall_check(Path::new(input), None),
        [command, input, brush] if command == "wall-check" => {
            wall_check(Path::new(input), Some(brush))
        }
        [command, input, map] if command == "wallize-check" => {
            wallize_check(Path::new(input), Path::new(map))
        }
        [command, input] if command == "building-check" => {
            building_check(Path::new(input), None, None)
        }
        [command, input, brush] if command == "building-check" => {
            building_check(Path::new(input), Some(brush), None)
        }
        [command, input, brush, target] if command == "building-check" => {
            building_check(Path::new(input), Some(brush), Some(target))
        }
        [command, input] if command == "carpet-check" => carpet_check(Path::new(input), None),
        [command, input, brush] if command == "carpet-check" => {
            carpet_check(Path::new(input), Some(brush))
        }
        [command, input, map] if command == "carpetize-check" => {
            carpetize_check(Path::new(input), Path::new(map))
        }
        [command, input] if command == "table-check" => table_check(Path::new(input), None),
        [command, input, brush] if command == "table-check" => {
            table_check(Path::new(input), Some(brush))
        }
        [command, input, map] if command == "tableize-check" => {
            tableize_check(Path::new(input), Path::new(map))
        }
        [command, input] if command == "doodad-check" => doodad_check(Path::new(input), None, 0),
        [command, input, brush] if command == "doodad-check" => {
            doodad_check(Path::new(input), Some(brush), 0)
        }
        [command, input, brush, variation] if command == "doodad-check" => doodad_check(
            Path::new(input),
            Some(brush),
            variation.parse().unwrap_or(0),
        ),
        [command, input] if command == "special-check" => special_check(Path::new(input)),
        [command, input] if command == "replace-check" => {
            replace_check(Path::new(input), None, None)
        }
        [command, input, from, to] if command == "replace-check" => replace_check(
            Path::new(input),
            Some(from.parse().map_err(|_| format!("bad item id: {from}"))?),
            Some(to.parse().map_err(|_| format!("bad item id: {to}"))?),
        ),
        [command, input] if command == "history-check" => history_check(Path::new(input)),
        [command, input, map] if command == "copybuffer-check" => {
            copybuffer_check(Path::new(input), Path::new(map))
        }
        [command, input] if command == "menubar-check" => menubar_check(Path::new(input)),
        [command, input] if command == "font-check" => font_check(Path::new(input)),
        [command, input] if command == "window-check" => window_check(Path::new(input)),
        [command, input] if command == "search-check" => {
            search_check(Path::new(input), None, None)
        }
        [command, input, materials] if command == "search-check" => {
            search_check(Path::new(input), Some(Path::new(materials)), None)
        }
        [command, input, materials, items] if command == "search-check" => search_check(
            Path::new(input),
            Some(Path::new(materials)),
            Some(Path::new(items)),
        ),
        [command, input] if command == "cleanup-check" => {
            cleanup_check(Path::new(input), None, None)
        }
        [command, input, materials] if command == "cleanup-check" => {
            cleanup_check(Path::new(input), Some(Path::new(materials)), None)
        }
        [command, input, materials, items] if command == "cleanup-check" => cleanup_check(
            Path::new(input),
            Some(Path::new(materials)),
            Some(Path::new(items)),
        ),
        [command, input] if command == "map-check" => map_check(Path::new(input), None),
        [command, input] if command == "import-check" => import_check(Path::new(input)),
        [command, input] if command == "static-export-check" => {
            static_export_check(Path::new(input), None)
        }
        [command, input, items] if command == "static-export-check" => {
            static_export_check(Path::new(input), Some(Path::new(items)))
        }
        [command, input] if command == "mapdata-check" => {
            mapdata_check(Path::new(input), None, None)
        }
        [command, input, items] if command == "mapdata-check" => {
            mapdata_check(Path::new(input), Some(Path::new(items)), None)
        }
        [command, input, items, client] if command == "mapdata-check" => mapdata_check(
            Path::new(input),
            Some(Path::new(items)),
            Some(Path::new(client)),
        ),
        [command, input, out] if command == "mapdata-export" => {
            mapdata_export(Path::new(input), Path::new(out), None, None)
        }
        [command, input, out, items] if command == "mapdata-export" => {
            mapdata_export(Path::new(input), Path::new(out), Some(Path::new(items)), None)
        }
        [command, input, out, items, client] if command == "mapdata-export" => mapdata_export(
            Path::new(input),
            Path::new(out),
            Some(Path::new(items)),
            Some(Path::new(client)),
        ),
        [command, input, out] if command == "static-export" => {
            static_export(Path::new(input), Path::new(out), None, None)
        }
        [command, input, out, items] if command == "static-export" => {
            static_export(Path::new(input), Path::new(out), Some(Path::new(items)), None)
        }
        [command, input, out, items, client] if command == "static-export" => static_export(
            Path::new(input),
            Path::new(out),
            Some(Path::new(items)),
            Some(Path::new(client)),
        ),
        [command, input] if command == "lua-check" => lua_check(Path::new(input)),
        [command, input] if command == "lua-run" => lua_run(Path::new(input)),
        [command, input] if command == "assets-restore" => {
            assets_restore(Path::new(input), None)
        }
        [command, input, index] if command == "assets-restore" => {
            assets_restore(Path::new(input), Some(index))
        }
        [command, input] if command == "tilesets-export-check" => {
            tilesets_export_check(Path::new(input), None, None)
        }
        [command, input, items] if command == "tilesets-export-check" => {
            tilesets_export_check(Path::new(input), Some(Path::new(items)), None)
        }
        [command, input, items, output] if command == "tilesets-export-check" => {
            tilesets_export_check(Path::new(input), Some(Path::new(items)), Some(Path::new(output)))
        }
        [command, input] if command == "tileset-edit-check" => {
            tileset_edit_check(Path::new(input), None)
        }
        [command, input, items] if command == "tileset-edit-check" => {
            tileset_edit_check(Path::new(input), Some(Path::new(items)))
        }
        [command, input] if command == "jump-check" => jump_check(Path::new(input), None),
        [command, input, items] if command == "jump-check" => {
            jump_check(Path::new(input), Some(Path::new(items)))
        }
        [command, input, items] if command == "map-check" => {
            map_check(Path::new(input), Some(Path::new(items)))
        }
        [command] if command == "settings-check" => settings_check(None),
        [command, input] if command == "settings-check" => {
            settings_check(Some(Path::new(input)))
        }
        [command, input] if command == "properties-check" => {
            properties_check(Path::new(input), None, None)
        }
        [command, input, items] if command == "properties-check" => {
            properties_check(Path::new(input), Some(Path::new(items)), None)
        }
        [command, input, items, items_xml] if command == "properties-check" => properties_check(
            Path::new(input),
            Some(Path::new(items)),
            Some(Path::new(items_xml)),
        ),
        [command, input] if command == "animation-check" => {
            animation_check(Path::new(input))
        }
        [command, input] if command == "outfit-check" => outfit_check(Path::new(input)),
        [command, input] if command == "icon-check" => icon_check(Path::new(input), None),
        [command, input, items] if command == "icon-check" => {
            icon_check(Path::new(input), Some(Path::new(items)))
        }
        [command, input] if command == "item-check" => {
            item_check(Path::new(input), None, None)
        }
        [command, input, items_xml] if command == "item-check" => {
            item_check(Path::new(input), Some(Path::new(items_xml)), None)
        }
        [command, input, items_xml, materials] if command == "item-check" => item_check(
            Path::new(input),
            Some(Path::new(items_xml)),
            Some(Path::new(materials)),
        ),
        [command, input] if command == "creature-check" => {
            creature_check(Path::new(input), None, None)
        }
        [command, input, monsters] if command == "creature-check" => {
            creature_check(Path::new(input), Some(Path::new(monsters)), None)
        }
        [command, input, monsters, npcs] if command == "creature-check" => {
            creature_check(Path::new(input), Some(Path::new(monsters)), Some(Path::new(npcs)))
        }
        [command, input, sprite] if command == "sprite-inspect" => {
            sprite_inspect(Path::new(input), sprite)
        }
        [command, input, output] if command == "roundtrip" => {
            roundtrip(Path::new(input), Path::new(output))
        }
        [command, input, output] if command == "convert" => {
            convert(Path::new(input), Path::new(output))
        }
        _ => Err(
            "usage:\n  rme-cli inspect <map.otbm>\n  rme-cli verify <map.otbm>\n  rme-cli semantic-verify <map.otbm>\n  rme-cli data-inspect <clients.xml|items.xml|materials.xml|items.otb>\n  rme-cli roundtrip <input.otbm> <output.otbm>\n  rme-cli convert <input.otbm|input.otgz|input.otmm> <output.otbm|output.otgz|output.otmm>\n  rme-cli assets-inspect <client-dir>\n  rme-cli sprite-inspect <client-dir> <sprite-id>\n  rme-cli ground-check <materials.xml> [brush] [surround-brush]\n  rme-cli bitmap-check <materials.xml> [brush] [surround-brush]\n  rme-cli bitmap-image-check <image.png|bmp|jpg> <materials.xml> [brush]\n  rme-cli borderize-check <materials.xml> <map.otbm>\n  rme-cli border-ops-check <materials.xml> <map.otbm>\n  rme-cli wall-check <materials.xml> [brush]\n  rme-cli wallize-check <materials.xml> <map.otbm>\n  rme-cli building-check <materials.xml> [brush] [target-brush]\n  rme-cli carpet-check <materials.xml> [brush]\n  rme-cli carpetize-check <materials.xml> <map.otbm>\n  rme-cli table-check <materials.xml> [brush]\n  rme-cli tableize-check <materials.xml> <map.otbm>\n  rme-cli doodad-check <materials.xml> [brush] [variation]\n  rme-cli special-check <map.otbm>\n  rme-cli replace-check <map.otbm> [from-id to-id]\n  rme-cli history-check <map.otbm>\n  rme-cli copybuffer-check <materials.xml> <map.otbm>\n  rme-cli menubar-check <menubar.xml>\n  rme-cli font-check <font.ttf>\n  rme-cli window-check <menubar.xml>\n  rme-cli search-check <map.otbm> [materials.xml] [appearances.dat|items.otb]\n  rme-cli cleanup-check <map.otbm> [materials.xml] [appearances.dat|items.otb]\n  rme-cli map-check <map.otbm> [appearances.dat|items.otb]\n  rme-cli import-check <map.otbm>\n  rme-cli tilesets-export-check <materials.xml> [appearances.dat|items.otb] [out.xml]\n  rme-cli tileset-edit-check <materials.xml> [appearances.dat|items.otb]\n  rme-cli jump-check <materials.xml> [appearances.dat|items.otb]\n  rme-cli settings-check [rme.cfg]\n  rme-cli properties-check <map.otbm> [appearances.dat|items.otb] [items.xml]\n  rme-cli animation-check <appearances.dat>\n  rme-cli outfit-check <appearances.dat>\n  rme-cli icon-check <materials.xml> [appearances.dat|items.otb]\n  rme-cli item-check <appearances.dat|items.otb> [items.xml] [materials.xml]\n  rme-cli creature-check <map.otbm> [monsters-dir] [npcs-dir]\n  rme-cli creature-import-check <monster|npc> <file.xml> [more.xml...]\n  rme-cli static-export-check <map.otbm> [appearances.dat|items.otb]\n  rme-cli mapdata-check <map.otbm> [appearances.dat|items.otb] [client-dir]\n  rme-cli static-export <map.otbm> <out-dir> [appearances.dat|items.otb] [client-assets-dir]\n  rme-cli mapdata-export <map.otbm> <out-dir> [appearances.dat|items.otb] [client-dir]\n  rme-cli assets-restore <assets-dir> [snapshot-index|list]\n  rme-cli lua-check <scripts-dir>\n  rme-cli lua-run <script.lua>\n  rme-cli minimap-export <map.otbm> <out-dir> [otmm|png|bmp] [all|ground|floor:N] [appearances.dat|items.otb]"
                .to_owned(),
        ),
    }
}

/// File → Import Monsters/NPC headless: imports each XML file in
/// order into a fresh database (the menu handlers' loop), reports
/// added/replaced/warnings per file, then re-imports everything
/// and requires the type count to stay put with nothing new —
/// re-import only replaces, as in the original. A file the
/// original would reject fails with its message-box wording.
/// Cyclopedia static house export headless: generate `staticdata`
/// and `staticmapdata` protobufs from the map (houses XML next to
/// it) and require decode → re-encode to be byte-identical, every
/// preview's skip walk to cover exactly its volume, and the house
/// counts to agree between the two files.
fn static_export_check(map_path: &Path, items_path: Option<&Path>) -> Result<(), String> {
    let map = load_map_full(map_path)?;
    let mut database = rme_data::ItemDatabase::new();
    if let Some(items) = items_path {
        let bytes = fs::read(items).map_err(|e| format!("{}: {e}", items.display()))?;
        if items.file_name().is_some_and(|name| name == "items.otb") {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let parsed = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_appearances(&parsed);
        }
    }

    let static_data = rme_data::generate_static_data(&map, None);
    let static_bytes = static_data.encode();
    let decoded = rme_data::StaticData::decode(&static_bytes).map_err(|e| e.to_string())?;
    if decoded != static_data || decoded.encode() != static_bytes {
        return Err("staticdata decode/re-encode mismatch".to_owned());
    }

    let (static_map, report) = rme_data::generate_static_map_data(&map, &database, None);
    let map_bytes = static_map.encode();
    let decoded_map = rme_data::StaticMapData::decode(&map_bytes).map_err(|e| e.to_string())?;
    if decoded_map != static_map || decoded_map.encode() != map_bytes {
        return Err("staticmapdata decode/re-encode mismatch".to_owned());
    }
    let mut preview_tiles = 0usize;
    let mut preview_items = 0usize;
    for house in &static_map.houses {
        let (width, height, floors) = house
            .dimensions
            .as_ref()
            .map(|dimensions| dimensions.tuple())
            .ok_or_else(|| "staticmapdata house without dimensions".to_owned())?;
        let volume = u64::from(width) * u64::from(height) * u64::from(floors);
        if house.covered_cells() != volume {
            return Err(format!(
                "house {:?}: skip walk covers {} of {volume} cells",
                house.house_id,
                house.covered_cells()
            ));
        }
        preview_tiles += house.tiles.len();
        preview_items += house
            .tiles
            .iter()
            .map(|tile| tile.items.len())
            .sum::<usize>();
    }
    println!(
        "static-export-check {}: {} houses in staticdata ({} B), staticmapdata {} attempted, {} exported, {} failed ({} B), {preview_tiles} preview tiles, {preview_items} preview items",
        map_path.display(),
        static_data.houses.len(),
        static_bytes.len(),
        report.attempted,
        report.exported,
        report.failed_house_names.len(),
        map_bytes.len(),
    );
    Ok(())
}

/// Shared inputs for the Cyclopedia mapdata commands: the map, the
/// minimap database from `appearances.dat`/`items.otb`, and — with
/// a client dir — the satellite database + sprite store.
type SatelliteInputs = (
    rme_data::SatelliteDatabase,
    rme_data::SpriteStore,
    rme_data::SatelliteRenderCache,
);

fn cyclopedia_map_inputs(
    map_path: &Path,
    items_path: Option<&Path>,
    client_dir: Option<&Path>,
) -> Result<(Map, rme_data::MinimapDatabase, Option<SatelliteInputs>), String> {
    let map = load_map_full(map_path)?;
    let mut database = rme_data::ItemDatabase::new();
    let mut appearances = None;
    if let Some(items) = items_path {
        let bytes = fs::read(items).map_err(|e| format!("{}: {e}", items.display()))?;
        if items.file_name().is_some_and(|name| name == "items.otb") {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let parsed = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_appearances(&parsed);
            appearances = Some(parsed);
        }
    }
    let minimap_database = rme_data::MinimapDatabase::from_item_database(&database);
    let satellite = match client_dir {
        Some(client_dir) => {
            let client = rme_data::ClientAssets::open(client_dir).map_err(|e| e.to_string())?;
            let appearances = match appearances {
                Some(appearances) => appearances,
                None => client.load_appearances().map_err(|e| e.to_string())?,
            };
            Some((
                rme_data::SatelliteDatabase::from_item_database(&database, &appearances),
                rme_data::SpriteStore::new(client.catalog.clone()),
                rme_data::SatelliteRenderCache::new(),
            ))
        }
        None => None,
    };
    Ok((map, minimap_database, satellite))
}

/// Cyclopedia `mapdata` headless
/// (`IOMapOTBM::serializeCyclopediaMapData`): floor plans, chunk
/// jobs, navigation + minimap + satellite rasters (resampled
/// minimap fallback without a client dir, as in the original),
/// BMP V4 + CIP LZMA assets (each decoded back; filename hashes
/// are the original's SHA-256 of the BMP) and the `MapData`
/// protobuf, requiring encode -> decode -> re-encode to be
/// byte-identical.
fn mapdata_check(
    map_path: &Path,
    items_path: Option<&Path>,
    client_dir: Option<&Path>,
) -> Result<(), String> {
    let (map, minimap_database, mut satellite) =
        cyclopedia_map_inputs(map_path, items_path, client_dir)?;
    let (plans, min_x, min_y, max_x, max_y) = rme_data::collect_floor_plans(&map)
        .ok_or_else(|| "map has no cyclopedia tile data".to_owned())?;
    let floors_with_data = plans.iter().filter(|plan| plan.bounds.is_some()).count();
    let mut context =
        satellite
            .as_mut()
            .map(|(database, sprites, cache)| rme_data::SatelliteContext {
                database,
                sprites,
                cache,
                icon_background: 0,
            });
    let mut progress = |_done: i32, _message: &str| true;
    let serialized = rme_data::serialize_cyclopedia_map_data(
        &map,
        &minimap_database,
        context.as_mut(),
        &mut progress,
    )?;
    let mut asset_bytes = 0usize;
    for (filename, bytes) in &serialized.assets {
        asset_bytes += bytes.len();
        let bmp = rme_data::decode_cip_lzma_asset(bytes)
            .ok_or_else(|| format!("{filename}: CIP LZMA asset decode failed"))?;
        if !filename.contains(&rme_data::sha256_hex(&bmp)) {
            return Err(format!("{filename}: filename hash is not the BMP hash"));
        }
    }
    let bytes = serialized.data.encode();
    let decoded = rme_data::MapData::decode(&bytes).map_err(|e| e.to_string())?;
    if decoded != serialized.data || decoded.encode() != bytes {
        return Err("mapdata decode/re-encode mismatch".to_owned());
    }
    println!(
        "mapdata-check {}: {floors_with_data} floors with data, bounds ({min_x}, {min_y})-({max_x}, {max_y}), {} jobs, {} minimap+satellite assets ({} satellite), {} navigation assets, {} chunks without coloured data, {} raster B, {asset_bytes} encoded asset B (all decoded back to their BMP), mapdata {} B",
        map_path.display(),
        serialized.jobs,
        serialized.data.map_assets.len(),
        serialized.satellite_assets,
        serialized.data.navigation_assets.len(),
        serialized.skipped_no_data,
        serialized.raster_bytes,
        bytes.len(),
    );
    Ok(())
}

/// Cyclopedia mapdata export to a directory
/// (`IOMapOTBM::saveCyclopediaMapData`): template merge preserving
/// area/NPC/subarea data, hash-named `map-<sha256>.dat` + assets,
/// `bkps` snapshot, catalog update. The client dir doubles as the
/// client-assets root templates/staticmapdata may come from and
/// the satellite sprite source. Verifies the written filename
/// hashes to its content, the catalog points at it and every
/// referenced asset exists.
fn mapdata_export(
    map_path: &Path,
    out_dir: &Path,
    items_path: Option<&Path>,
    client_dir: Option<&Path>,
) -> Result<(), String> {
    let (map, minimap_database, mut satellite) =
        cyclopedia_map_inputs(map_path, items_path, client_dir)?;
    let mut context =
        satellite
            .as_mut()
            .map(|(database, sprites, cache)| rme_data::SatelliteContext {
                database,
                sprites,
                cache,
                icon_background: 0,
            });
    let mut progress = |_done: i32, _message: &str| true;
    let report = rme_data::save_cyclopedia_map_data(
        &map,
        &minimap_database,
        context.as_mut(),
        out_dir,
        client_dir,
        &mut progress,
    );
    for error in &report.errors {
        println!("mapdata-export: {error}");
    }
    if !report.success {
        return Err("cyclopedia mapdata export failed".to_owned());
    }
    let base = Path::new(&report.output_base_path);
    let bytes = fs::read(base.join(&report.map_data_file_name))
        .map_err(|e| format!("{}: {e}", report.map_data_file_name))?;
    if rme_data::catalog_data_filename("map", &bytes) != report.map_data_file_name {
        return Err(format!(
            "{}: filename hash does not match content",
            report.map_data_file_name
        ));
    }
    let catalog = rme_data::load_catalog_files(base)
        .ok_or_else(|| "catalog-content.json does not name the export".to_owned())?;
    if catalog.map_file_name != report.map_data_file_name {
        return Err("catalog-content.json does not point at the written mapdata".to_owned());
    }
    let written = rme_data::MapData::decode(&bytes).map_err(|e| e.to_string())?;
    for asset in written.map_assets.iter().chain(&written.navigation_assets) {
        if let Some(filename) = &asset.filename {
            if !base.join(std::path::Path::new(filename)).exists() {
                return Err(format!("referenced asset missing: {filename}"));
            }
        }
    }
    println!(
        "mapdata-export {} -> {}: {} map assets, {} navigation assets, {} files written, template merged: {}; {}",
        map_path.display(),
        report.output_base_path,
        report.map_assets,
        report.navigation_assets,
        report.assets_written,
        report.template_merged,
        report.map_data_file_name,
    );
    Ok(())
}

/// Cyclopedia static house export to a directory
/// (`IOMapOTBM::saveStaticData`): template merge when a template
/// matches, hash-named files, `bkps` snapshot, catalog update.
/// Verifies the written filenames hash to their content and the
/// catalog points at them.
fn static_export(
    map_path: &Path,
    out_dir: &Path,
    items_path: Option<&Path>,
    client_assets_dir: Option<&Path>,
) -> Result<(), String> {
    let map = load_map_full(map_path)?;
    let mut database = rme_data::ItemDatabase::new();
    if let Some(items) = items_path {
        let bytes = fs::read(items).map_err(|e| format!("{}: {e}", items.display()))?;
        if items.file_name().is_some_and(|name| name == "items.otb") {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let parsed = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_appearances(&parsed);
        }
    }
    let report = rme_data::save_static_data(&map, &database, out_dir, client_assets_dir, &[]);
    for error in &report.errors {
        println!("static-export: {error}");
    }
    if !report.success {
        return Err("static house export failed".to_owned());
    }
    let base = Path::new(&report.output_base_path);
    for (prefix, name) in [
        ("staticdata", &report.static_data_file_name),
        ("staticmapdata", &report.static_map_data_file_name),
    ] {
        let bytes = fs::read(base.join(name)).map_err(|e| format!("{name}: {e}"))?;
        if rme_data::catalog_data_filename(prefix, &bytes) != *name {
            return Err(format!("{name}: filename hash does not match content"));
        }
    }
    let catalog = rme_data::load_catalog_files(base)
        .ok_or_else(|| "catalog-content.json does not name the export".to_owned())?;
    if catalog.static_data_file_name != report.static_data_file_name
        || catalog.static_map_data_file_name != report.static_map_data_file_name
    {
        return Err("catalog-content.json does not point at the written files".to_owned());
    }
    println!(
        "static-export {} -> {}: {} houses ({} generated), staticmapdata {} attempted, {} exported, {} failed, {} final; {} + {}",
        map_path.display(),
        report.output_base_path,
        report.static_data_final_houses,
        report.static_data_generated_houses,
        report.static_map_attempted_houses,
        report.static_map_generated_houses,
        report.failed_static_map_houses.len(),
        report.static_map_final_houses,
        report.static_data_file_name,
        report.static_map_data_file_name,
    );
    Ok(())
}

/// Restore a client-assets backup snapshot headless
/// (`OnRevertCyclopediaAssets` without the dialogs): list the
/// `bkps` snapshots newest first, restore the chosen one (default
/// the newest) over the assets base resolved through
/// `catalog-content.json`, moving overwritten files into a fresh
/// `restore-<timestamp>` safety snapshot. `list` only prints.
fn assets_restore(dir: &Path, index: Option<&String>) -> Result<(), String> {
    let base = rme_data::resolve_catalog_base_path(dir);
    let snapshots = rme_data::collect_backup_snapshots(&base);
    if snapshots.is_empty() {
        return Err(format!(
            "No restorable backups were found in:\n{}",
            base.join("bkps").display()
        ));
    }
    for (position, snapshot) in snapshots.iter().enumerate() {
        println!("assets-restore: [{position}] {}", snapshot.label);
    }
    if index.is_some_and(|index| index == "list") {
        return Ok(());
    }
    let position = match index {
        Some(index) => index
            .parse::<usize>()
            .map_err(|_| format!("invalid snapshot index: {index}"))?,
        None => 0,
    };
    let snapshot = snapshots
        .get(position)
        .ok_or_else(|| format!("snapshot index out of range: {position}"))?;
    let report = rme_data::restore_backup_snapshot(&base, snapshot)?;
    println!(
        "assets-restore {}: restored {} files from {}; safety backup: {}",
        base.display(),
        report.restored_file_count,
        snapshot.label,
        report.safety_snapshot_path.display(),
    );
    Ok(())
}

fn creature_import_check(args: &[String]) -> Result<(), String> {
    use rme_data::{CreatureDatabase, CreatureKind};
    let (kind, label) = match args.first().map(String::as_str) {
        Some("monster") => (CreatureKind::Monster, "monsters"),
        Some("npc") => (CreatureKind::Npc, "NPCs"),
        _ => return Err("usage: creature-import-check <monster|npc> <file.xml>...".to_owned()),
    };
    let files = &args[1..];
    if files.is_empty() {
        return Err("usage: creature-import-check <monster|npc> <file.xml>...".to_owned());
    }
    let mut database = CreatureDatabase::new(kind);
    let (mut added, mut replaced, mut warnings) = (0usize, 0usize, 0usize);
    for file in files {
        let report = database
            .import_xml_from_ot_report(Path::new(file))
            .map_err(|error| format!("Error OT data file \"{file}\".\n{error}"))?;
        println!(
            "creature-import-check {file}: {} new, {} replaced, {} warnings",
            report.added.len(),
            report.replaced.len(),
            report.warnings.len()
        );
        for warning in &report.warnings {
            println!("  warning: {warning}");
        }
        added += report.added.len();
        replaced += report.replaced.len();
        warnings += report.warnings.len();
    }
    let types = database.len();
    for file in files {
        let report = database
            .import_xml_from_ot_report(Path::new(file))
            .map_err(|error| format!("Error OT data file \"{file}\".\n{error}"))?;
        // An empty monster name always re-adds (`operator[]`
        // returns null for it); anything else must replace.
        if report.added.iter().any(|name| !name.is_empty()) {
            return Err(format!(
                "re-import of {file} added {:?} instead of replacing",
                report.added
            ));
        }
    }
    if database.len() != types {
        return Err("re-import changed the type count".to_owned());
    }
    println!(
        "creature-import-check {label}: {} file(s), {added} new, {replaced} replaced, {warnings} warnings, {types} types, re-import replaces only",
        files.len()
    );
    Ok(())
}

/// Parses an `rme.cfg` (or the defaults), roundtrips it through
/// the wxFileConfig serializer and reports the headline settings.
fn settings_check(path: Option<&Path>) -> Result<(), String> {
    let settings = match path {
        Some(path) => {
            let text = fs::read_to_string(path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            Settings::from_config_str(&text)
        }
        None => Settings::new(),
    };
    let reloaded = Settings::from_config_str(&settings.to_config_string());
    if reloaded != settings {
        return Err("settings config roundtrip changed values".to_owned());
    }
    println!(
        "settings-check {}: welcome={}, automagic={}, undo_size={}, undo_mem_mb={}, group_actions={}, actions_history_visible={}, recent={:?}, unknown_entries={}, roundtrip ok",
        path.map_or("defaults".to_owned(), |path| path.display().to_string()),
        settings.get_boolean(ConfigKey::WelcomeDialog),
        settings.get_boolean(ConfigKey::UseAutomagic),
        settings.get_integer(ConfigKey::UndoSize),
        settings.get_integer(ConfigKey::UndoMemSize),
        settings.get_boolean(ConfigKey::GroupActions),
        settings.get_boolean(ConfigKey::ActionsHistoryVisible),
        settings.recent_files(),
        settings.unknown_entries().len(),
    );
    Ok(())
}

/// Parses `data/menubar.xml` like `MainMenuBar::Load`: menu tree,
/// action registry kinds and hotkeys; fails on warnings or duplicate
/// hotkeys so a broken shipped file is caught.
fn font_check(path: &Path) -> Result<(), String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    // The bundled-font path of initFontAtlas: a readable file that
    // stb_truetype rejects falls back without trying a system font.
    let font = rme_editor::gl_renderer::resolve_font_atlas(Some(&bytes), None);
    let width = |c: u8| font.advances[(c - 32) as usize];
    println!(
        "font-check {}: atlas {}x{} filter {:#x}, ascent {:.4}, lineHeight {:.4}, glyphs packed {}/96, advances space {:.4} A {:.4} a {:.4} g {:.4} j {:.4} Q {:.4}",
        path.display(),
        font.tex_w,
        font.tex_h,
        font.texture_filter,
        font.ascent,
        font.line_height,
        font.glyphs_packed,
        width(b' '),
        width(b'A'),
        width(b'a'),
        width(b'g'),
        width(b'j'),
        width(b'Q'),
    );
    Ok(())
}

fn menubar_check(path: &Path) -> Result<(), String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let bar = rme_data::MenuBar::parse(&bytes).map_err(|error| error.to_string())?;
    let top: Vec<String> = bar.menus.iter().filter_map(|menu| menu.label()).collect();
    let check = bar
        .items()
        .iter()
        .filter(|(_, node)| {
            matches!(
                node,
                rme_data::MenuNode::Item {
                    kind: rme_data::MenuItemKind::Check,
                    ..
                }
            )
        })
        .count();
    let radio = bar
        .items()
        .iter()
        .filter(|(_, node)| {
            matches!(
                node,
                rme_data::MenuNode::Item {
                    kind: rme_data::MenuItemKind::Radio,
                    ..
                }
            )
        })
        .count();
    println!(
        "menubar-check {}: {} top menus {:?}, {} menus, {} items ({} check, {} radio), {} separators, {} hotkeys, {} registered actions, {} warnings",
        path.display(),
        top.len(),
        top,
        bar.menu_count(),
        bar.item_count(),
        check,
        radio,
        bar.separator_count(),
        bar.hotkeys().len(),
        rme_data::MENU_ACTIONS.len(),
        bar.warnings.len()
    );
    // Items without a hotkey warn in the original too
    // (`Create("")`); only warnings past that quirk fail.
    let unexpected = bar.unexpected_warnings();
    for warning in &unexpected {
        eprintln!("warning: {warning}");
    }
    let duplicates = bar.duplicate_hotkeys();
    for (hotkey, actions) in &duplicates {
        eprintln!("duplicate hotkey {hotkey}: {}", actions.join(", "));
    }
    if !unexpected.is_empty() || !duplicates.is_empty() {
        return Err("menubar.xml has warnings or duplicate hotkeys".to_owned());
    }
    Ok(())
}

/// File/View/Window dispatch check against the shipped
/// `data/menubar.xml`: every action this chunk wires must be in
/// the registry with the original kind, the Toolbars submenu must
/// list exactly the four bars the shipped file lists (Indicators
/// is registered but absent), toolbar defaults must match
/// `Settings::IO`, and the screenshot naming/path quirks must hold.
fn window_check(path: &Path) -> Result<(), String> {
    use rme_editor::{
        screenshot_path, toolbar_checked, toolbar_position_valid, ScreenshotFormat,
        BRUSH_SIZE_STEPS, TOOLBAR_TOGGLES,
    };
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let bar = rme_data::MenuBar::parse(&bytes).map_err(|error| error.to_string())?;
    let unexpected = bar.unexpected_warnings();
    if !unexpected.is_empty() {
        return Err(format!("menubar.xml warnings: {unexpected:?}"));
    }
    let kind_of = |action: &str| {
        rme_data::MENU_ACTIONS
            .iter()
            .find(|(name, _)| *name == action)
            .map(|(_, kind)| *kind)
    };
    let mut wired = Vec::new();
    for action in [
        "RELOAD_DATA",
        "EXIT",
        "NEW_VIEW",
        "TOGGLE_FULLSCREEN",
        "TAKE_SCREENSHOT",
        "WIN_MINIMAP",
        "WIN_ACTIONS_HISTORY",
        "WIN_SQLITE_MATERIALS_INSPECTOR",
        "NEW_PALETTE",
        "GOTO_WEBSITE",
    ] {
        match kind_of(action) {
            Some(rme_data::MenuItemKind::Normal) => wired.push(action),
            other => return Err(format!("{action} registered as {other:?}, want Normal")),
        }
    }
    for toggle in TOOLBAR_TOGGLES {
        match kind_of(toggle.action) {
            Some(rme_data::MenuItemKind::Check) => wired.push(toggle.action),
            other => {
                return Err(format!(
                    "{} registered as {other:?}, want Check",
                    toggle.action
                ))
            }
        }
    }
    // The shipped Toolbars submenu lists four bars; Indicators is
    // the registered-but-absent fifth.
    let in_file: Vec<&str> = bar
        .items()
        .iter()
        .filter_map(|(_, node)| match node {
            rme_data::MenuNode::Item { action, .. } if action.starts_with("VIEW_TOOLBARS_") => {
                Some(action.as_str())
            }
            _ => None,
        })
        .collect();
    if in_file
        != [
            "VIEW_TOOLBARS_BRUSHES",
            "VIEW_TOOLBARS_POSITION",
            "VIEW_TOOLBARS_SIZES",
            "VIEW_TOOLBARS_STANDARD",
        ]
    {
        return Err(format!("Toolbars submenu lists {in_file:?}"));
    }
    let settings = Settings::new();
    let shown: Vec<&str> = TOOLBAR_TOGGLES
        .iter()
        .filter(|toggle| toolbar_checked(&settings, toggle))
        .map(|toggle| toggle.label)
        .collect();
    if shown != ["Standard"] {
        return Err(format!("default shown toolbars {shown:?}, want [Standard]"));
    }
    if BRUSH_SIZE_STEPS
        .iter()
        .map(|step| step.original_size)
        .collect::<Vec<_>>()
        != [0, 1, 2, 4, 6, 8, 11]
    {
        return Err("brush size steps diverged".to_owned());
    }
    if toolbar_position_valid(0, 0, 0) || !toolbar_position_valid(100, 100, 7) {
        return Err("toolbar position validation diverged".to_owned());
    }
    let (shot, format, warning) = screenshot_path("shots", "gif", 1_797_632_704);
    if format != ScreenshotFormat::Png
        || warning.is_none()
        || shot != Path::new("screenshot_2026-12-18-22-25-4.png")
    {
        return Err(format!("screenshot path quirk diverged: {shot:?}"));
    }
    println!(
        "window-check {}: {} wired File/View/Window actions, Toolbars submenu {:?} (+Indicators registered only), default shown {:?}, brush sizes {:?}, screenshot {}",
        path.display(),
        wired.len(),
        in_file,
        shown,
        BRUSH_SIZE_STEPS
            .iter()
            .map(|step| step.original_size)
            .collect::<Vec<_>>(),
        shot.display()
    );
    Ok(())
}

fn load(path: &Path) -> Result<(Vec<u8>, Document), String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let bytes = if rme_data::is_otgz_path(path) {
        rme_data::extract_otbm(&bytes)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?
    } else {
        bytes
    };
    let document = Document::parse(&bytes)
        .map_err(|error| format!("cannot parse {}: {error}", path.display()))?;
    Ok((bytes, document))
}

/// Full map load like the editor: OTGZ carries its houses/spawns XML
/// inside the archive; OTBM reads the external files next to it;
/// legacy OTMM carries houses/spawns inline.
fn load_map_full(path: &Path) -> Result<Map, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    rme_data::IoMap::new()
        .load_map(path, &bytes, true)
        .map_err(|error| format!("cannot load {}: {error}", path.display()))
}

/// Actions-history check on a real map: paint + erase + clear as
/// three typed actions, then walk the history list to "Open Map"
/// and back, requiring the map to match the start/end snapshots
/// exactly (`ActionsHistoryWindow::OnListSelected` semantics).
fn history_check(path: &Path) -> Result<(), String> {
    use rme_editor::{clear_tiles, erase_top, paint_ground, ActionKind, History};

    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut map = Map::load_bytes(&bytes).map_err(|error| error.to_string())?;
    let start = map.clone();
    let mut positions = map
        .tiles
        .iter()
        .filter(|(_, tile)| tile.ground.is_some())
        .map(|(position, _)| *position);
    let a = positions
        .next()
        .ok_or_else(|| "map has no ground tiles".to_owned())?;
    let b = positions.next().unwrap_or(a);
    let c = positions.next().unwrap_or(b);

    let mut history = History::new();
    let ground = map.get_tile(a).unwrap().ground.as_ref().unwrap().id;
    history.push(paint_ground(&mut map, &[a], ground.wrapping_add(1).max(1)));
    history.push(erase_top(&mut map, &[b]));
    history.push(clear_tiles(&mut map, &[c]));
    if history.len() != 3 {
        return Err(format!("expected 3 actions, got {}", history.len()));
    }
    let end = map.clone();
    let entries = history.entries();
    let kinds: Vec<Option<ActionKind>> = entries.iter().map(|entry| entry.kind).collect();
    if kinds
        != [
            None,
            Some(ActionKind::Draw),
            Some(ActionKind::Erase),
            Some(ActionKind::DeleteTiles),
        ]
    {
        return Err(format!("unexpected history kinds: {kinds:?}"));
    }
    if history.goto(&mut map, 0) != 3 || map != start {
        return Err("goto Open Map did not restore the loaded map".to_owned());
    }
    if history.goto(&mut map, 2) != 2 || history.current_index() != 2 {
        return Err("goto middle row failed".to_owned());
    }
    if history.goto(&mut map, 99) != 1 || map != end {
        return Err("goto last row did not restore the edited map".to_owned());
    }
    println!(
        "history-check {}: {} tiles, rows [{}], goto 0/2/end exact, has_changes={}",
        path.display(),
        map.tile_count(),
        entries
            .iter()
            .map(|entry| entry.label.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        history.has_changes()
    );
    Ok(())
}

fn inspect(path: &Path) -> Result<(), String> {
    let (bytes, document) = load(path)?;
    let summary = document
        .summary()
        .map_err(|error| format!("cannot summarize {}: {error}", path.display()))?;

    println!("file: {}", path.display());
    if rme_data::is_otgz_path(path) {
        let archive =
            fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        println!("archive size: {} bytes", archive.len());
        println!(
            "OTBM raw version (archive header): {}",
            rme_data::otgz_otbm_version(&archive).map_err(|error| error.to_string())?
        );
        for entry in rme_data::otgz_entries(&archive).map_err(|error| error.to_string())? {
            println!("entry: {} ({} bytes)", entry.name, entry.size);
        }
    }
    println!("size: {} bytes", bytes.len());
    if document.identifier == rme_otbm::WILDCARD_IDENTIFIER {
        println!("identifier: 00 00 00 00 (wildcard)");
    } else {
        println!(
            "identifier: {}",
            String::from_utf8_lossy(&document.identifier)
        );
    }
    println!("OTBM raw version: {}", summary.otbm_version);
    println!("dimensions: {}x{}", summary.width, summary.height);
    if let (Some(major), Some(minor)) = (summary.major_item_version, summary.minor_item_version) {
        println!("item version: {major}.{minor}");
    }
    for description in &summary.descriptions {
        println!("description: {description}");
    }
    print_optional("monster spawn file", &summary.spawn_monster_file);
    print_optional("NPC spawn file", &summary.spawn_npc_file);
    print_optional("house file", &summary.house_file);
    print_optional("zone file", &summary.zone_file);
    println!("tile areas: {}", summary.tile_areas);
    println!("tiles: {}", summary.tiles);
    println!("house tiles: {}", summary.house_tiles);
    println!("item nodes: {}", summary.item_nodes);
    println!("towns: {}", summary.towns);
    println!("waypoints: {}", summary.waypoints);
    if let Some(bounds) = summary.bounds {
        println!(
            "tile bounds: x {}..={}, y {}..={}, z {}..={}",
            bounds.min_x, bounds.max_x, bounds.min_y, bounds.max_y, bounds.min_z, bounds.max_z
        );
    }
    if summary.unknown_header_attributes > 0 {
        println!(
            "warning: stopped header decoding at an unknown attribute; raw payload is preserved"
        );
    }
    Ok(())
}

fn print_optional(label: &str, value: &Option<String>) {
    if let Some(value) = value {
        println!("{label}: {value}");
    }
}

fn verify(path: &Path) -> Result<(), String> {
    let (bytes, document) = load(path)?;
    let serialized = document.serialize();
    let reparsed = Document::parse(&serialized)
        .map_err(|error| format!("serialized document does not parse again: {error}"))?;
    if reparsed != document {
        return Err("roundtrip changed the decoded node tree".to_owned());
    }
    println!(
        "OK: {} ({} bytes in, {} bytes canonical out)",
        path.display(),
        bytes.len(),
        serialized.len()
    );
    if rme_data::is_otgz_path(path) {
        let map = load_map_full(path)?;
        let archive =
            rme_data::save_otgz(&map).map_err(|error| format!("cannot save OTGZ: {error}"))?;
        let reloaded = rme_data::load_otgz(&archive)
            .map_err(|error| format!("saved OTGZ does not load again: {error}"))?;
        if !map.semantic_eq(&reloaded) {
            return Err("OTGZ roundtrip changed the map".to_owned());
        }
        println!(
            "OK otgz: {} tiles, {} houses, {} monster spawn areas, {} NPC spawn areas, {} bytes canonical archive",
            map.tile_count(),
            map.houses.len(),
            map.monster_spawns.len(),
            map.npc_spawns.len(),
            archive.len()
        );
    }
    Ok(())
}

fn roundtrip(input: &Path, output: &Path) -> Result<(), String> {
    if input == output {
        return Err("input and output paths must differ".to_owned());
    }
    let (_, document) = load(input)?;
    let serialized = document.serialize();
    let reparsed = Document::parse(&serialized)
        .map_err(|error| format!("serialized document does not parse again: {error}"))?;
    if reparsed != document {
        return Err("roundtrip changed the decoded node tree; output was not written".to_owned());
    }
    fs::write(output, &serialized)
        .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
    println!("wrote {} ({} bytes)", output.display(), serialized.len());
    Ok(())
}

fn semantic_verify(path: &Path) -> Result<(), String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let map = load_map_full(path)?;
    let saved = map.save_bytes();
    let mut reloaded = Map::load_bytes(&saved)
        .map_err(|error| format!("saved map does not load again: {error}"))?;
    // External XML is verified through its own serialize/parse cycle.
    rme_data::external::parse_houses(
        rme_data::external::serialize_houses(&map).as_bytes(),
        &mut reloaded,
    )
    .map_err(|error| format!("houses XML roundtrip failed: {error}"))?;
    rme_data::external::parse_zones(
        rme_data::external::serialize_zones(&map).as_bytes(),
        &mut reloaded,
    )
    .map_err(|error| format!("zones XML roundtrip failed: {error}"))?;
    rme_data::external::parse_monster_spawns(
        rme_data::external::serialize_monster_spawns(&map).as_bytes(),
        &mut reloaded,
    )
    .map_err(|error| format!("monster spawns XML roundtrip failed: {error}"))?;
    rme_data::external::parse_npc_spawns(
        rme_data::external::serialize_npc_spawns(&map).as_bytes(),
        &mut reloaded,
    )
    .map_err(|error| format!("NPC spawns XML roundtrip failed: {error}"))?;
    if !map.semantic_eq(&reloaded) {
        return Err("semantic roundtrip changed the map".to_owned());
    }
    println!(
        "OK semantic: {} ({} tiles, {} items, {} towns, {} waypoints, {} bytes in, {} bytes out, {} load warnings)",
        path.display(),
        map.tile_count(),
        map.item_count(),
        map.towns.len(),
        map.waypoints.len(),
        bytes.len(),
        saved.len(),
        map.warnings.len()
    );
    println!(
        "external: {} houses, {} zones, {} monster spawn areas, {} NPC spawn areas",
        map.houses.len(),
        map.zones.len(),
        map.monster_spawns.len(),
        map.npc_spawns.len()
    );
    for warning in map.warnings.iter().take(20) {
        println!("warning: {warning}");
    }
    Ok(())
}

fn data_inspect(path: &Path) -> Result<(), String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match name.as_str() {
        "clients.xml" => {
            let config =
                rme_data::ClientConfig::parse(&bytes).map_err(|error| error.to_string())?;
            println!(
                "clients.xml: {} OTB versions, {} clients, {} conversions",
                config.otbs.len(),
                config.clients.len(),
                config.conversions.len()
            );
            for client in &config.clients {
                println!(
                    "  {} (otb {}, otbm {:?}, default {}, visible {})",
                    client.name, client.otb, client.otbm_versions, client.default, client.visible
                );
            }
        }
        "menubar.xml" => {
            let bar = rme_data::MenuBar::parse(&bytes).map_err(|error| error.to_string())?;
            println!(
                "menubar.xml: {} menus, {} items, {} separators, {} hotkeys, {} warnings",
                bar.menu_count(),
                bar.item_count(),
                bar.separator_count(),
                bar.hotkeys().len(),
                bar.warnings.len()
            );
        }
        "items.xml" => {
            let items = rme_data::parse_items_xml(&bytes).map_err(|error| error.to_string())?;
            let expanded: u32 = items
                .iter()
                .map(|item| item.to_id.saturating_sub(item.from_id) + 1)
                .sum();
            println!(
                "items.xml: {} entries covering {} item ids",
                items.len(),
                expanded
            );
        }
        "appearances.dat" => {
            let appearances =
                rme_data::Appearances::parse(&bytes).map_err(|error| error.to_string())?;
            let grounds = appearances
                .objects
                .iter()
                .filter(|object| object.flags.as_ref().is_some_and(|f| f.is_ground()))
                .count();
            let containers = appearances
                .objects
                .iter()
                .filter(|object| object.flags.as_ref().is_some_and(|f| f.is_container()))
                .count();
            println!(
                "appearances.dat: {} objects (max id {}, {} grounds, {} containers), {} outfits, {} effects, {} missiles",
                appearances.objects.len(),
                appearances.max_object_id(),
                grounds,
                containers,
                appearances.outfits.len(),
                appearances.effects.len(),
                appearances.missiles.len()
            );
            if let Some(grass) = appearances.object(4526) {
                println!(
                    "  object 4526: name {:?}, first sprite {:?}",
                    grass.name,
                    grass.first_sprite_id()
                );
            }
        }
        "items.otb" => {
            let database =
                rme_data::OtbDatabase::parse(&bytes).map_err(|error| error.to_string())?;
            println!(
                "items.otb: version {}.{} build {}, {} item types, {} warnings",
                database.major_version,
                database.minor_version,
                database.build_number,
                database.items.len(),
                database.warnings.len()
            );
        }
        _ if name.ends_with(".xml") => {
            let database =
                rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
            println!(
                "{}: {} files, {} metaitems, {} brushes, {} borders, {} tilesets, {} warnings",
                path.display(),
                database.files_loaded,
                database.metaitem_ids.len(),
                database.brushes.len(),
                database.borders.len(),
                database.tilesets.len(),
                database.warnings.len()
            );
            for kind in ["ground", "wall", "doodad", "carpet", "table"] {
                println!("  {kind}: {}", database.brushes_of_kind(kind).count());
            }
        }
        _ => return Err(format!("unsupported data file: {}", path.display())),
    }
    Ok(())
}

fn assets_inspect(path: &Path) -> Result<(), String> {
    let assets = rme_data::ClientAssets::open(path).map_err(|error| error.to_string())?;
    println!("client: {} (version {})", path.display(), assets.version);
    println!("assets: {}", assets.assets_dir.display());
    let appearances = assets
        .load_appearances()
        .map_err(|error| error.to_string())?;
    println!(
        "appearances: {} objects (max id {}), {} outfits, {} effects, {} missiles",
        appearances.objects.len(),
        appearances.max_object_id(),
        appearances.outfits.len(),
        appearances.effects.len(),
        appearances.missiles.len()
    );
    println!(
        "sprite sheets: {}, sprites: {}",
        assets.catalog.sheets.len(),
        assets.catalog.sprites_count
    );
    for layout in [
        rme_data::SpriteLayout::OneByOne,
        rme_data::SpriteLayout::OneByTwo,
        rme_data::SpriteLayout::TwoByOne,
        rme_data::SpriteLayout::TwoByTwo,
    ] {
        let count = assets
            .catalog
            .sheets
            .iter()
            .filter(|sheet| sheet.layout == layout)
            .count();
        if count > 0 {
            let (width, height) = layout.sprite_size();
            println!("  {width}x{height}: {count} sheets");
        }
    }
    if !assets.catalog.other_types.is_empty() {
        println!("other catalog entries: {:?}", assets.catalog.other_types);
    }
    Ok(())
}

fn sprite_inspect(path: &Path, sprite: &str) -> Result<(), String> {
    let sprite_id: u32 = sprite
        .parse()
        .map_err(|_| format!("invalid sprite id: {sprite}"))?;
    let assets = rme_data::ClientAssets::open(path).map_err(|error| error.to_string())?;
    let sheet = assets
        .catalog
        .sheet_for(sprite_id)
        .ok_or_else(|| format!("no sheet contains sprite {sprite_id}"))?
        .clone();
    let mut store = rme_data::SpriteStore::new(assets.catalog.clone());
    let image = store
        .get_sprite(sprite_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("sprite {sprite_id} not found"))?;
    // FNV-1a over the BGRA pixels, for comparing decoders.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in &image.pixels {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let rgba = image.rgba();
    println!(
        "sprite {sprite_id}: {}x{} from {} (ids {}..={}, layout {:?})",
        image.width,
        image.height,
        sheet.file.display(),
        sheet.first_id,
        sheet.last_id,
        sheet.layout
    );
    println!(
        "  non-magenta {} / {} pixels, opaque {}, first pixel RGBA {:?}, fnv1a {hash:016x}",
        image.non_magenta_pixels(),
        image.width * image.height,
        image.opaque_pixels(),
        &rgba[0..4]
    );
    Ok(())
}

/// Resolves the ground brushes from a materials database and, when a
/// brush is named, paints a 3x3 block of it (optionally surrounded by
/// another brush) and prints the resulting tiles. Headless check of the
/// autoborder engine against real materials data.
fn ground_check(path: &Path, brush: Option<&str>, surround: Option<&str>) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let engine = rme_editor::GroundBrushes::from_materials(&database);
    println!(
        "{}: {} files, {} brushes ({} ground), {} borders, {} border items, {} load warnings, {} resolve warnings",
        path.display(),
        database.files_loaded,
        database.brushes.len(),
        engine.brush_count(),
        database.borders.len(),
        engine.border_item_count(),
        database.warnings.len(),
        engine.warnings.len()
    );
    for warning in database.warnings.iter().chain(&engine.warnings).take(20) {
        println!("warning: {warning}");
    }
    let Some(brush) = brush else {
        return Ok(());
    };
    if !engine.has_brush(brush) {
        return Err(format!("unknown ground brush: {brush}"));
    }
    if let Some(surround) = surround {
        if !engine.has_brush(surround) {
            return Err(format!("unknown ground brush: {surround}"));
        }
    }

    let mut map = Map::default();
    let mut roll = || 0;
    if let Some(surround) = surround {
        let positions: Vec<_> = (97..=103)
            .flat_map(|y| (97..=103).map(move |x| rme_core::Position::new(x, y, 7)))
            .collect();
        engine.paint(
            &mut map,
            &positions,
            surround,
            &rme_editor::PaintMode::Normal,
            false,
            &mut roll,
        );
    }
    let positions: Vec<_> = (99..=101)
        .flat_map(|y| (99..=101).map(move |x| rme_core::Position::new(x, y, 7)))
        .collect();
    engine.paint(
        &mut map,
        &positions,
        brush,
        &rme_editor::PaintMode::Normal,
        true,
        &mut roll,
    );

    for y in 97..=103 {
        for x in 97..=103 {
            let tile = map.tiles.get(&rme_core::Position::new(x, y, 7));
            let ground = tile
                .and_then(|tile| tile.ground.as_ref().map(|ground| ground.id))
                .map(|id| id.to_string())
                .unwrap_or_else(|| "-".into());
            let items: Vec<String> = tile
                .map(|tile| tile.items.iter().map(|item| item.id.to_string()).collect())
                .unwrap_or_default();
            print!("{ground:>6}[{}] ", items.join(","));
        }
        println!();
    }
    Ok(())
}

/// Bitmap-to-map headless core: detect colours in a synthetic image,
/// auto-suggest brushes from minimap colours, roundtrip a preset,
/// convert (centre brush in a surround, black + transparent corners
/// skipped) and undo/redo the single action.
fn bitmap_check(path: &Path, brush: Option<&str>, surround: Option<&str>) -> Result<(), String> {
    use rme_core::Position;
    use rme_editor::{
        auto_suggest_brushes, convert_bitmap, detect_colors, BitmapConvertSettings, BitmapPreset,
        ColorMapping, DetectedColor, GroundBrushes, History, MatchMode, RgbaImage,
    };

    let database = rme_data::MaterialsDatabase::load(path).map_err(|e| e.to_string())?;
    let grounds = GroundBrushes::from_materials(&database);
    let pick = |name: Option<&str>, fallback: &str, skip: Option<&str>| -> Result<String, String> {
        if let Some(name) = name {
            if !grounds.has_brush(name) {
                return Err(format!("unknown ground brush: {name}"));
            }
            return Ok(name.to_owned());
        }
        if grounds.has_brush(fallback) && Some(fallback) != skip {
            return Ok(fallback.to_owned());
        }
        grounds
            .brush_names()
            .find(|candidate| Some(*candidate) != skip)
            .map(str::to_owned)
            .ok_or_else(|| "no ground brushes in materials".to_owned())
    };
    let brush = pick(brush, "grass", None)?;
    let surround = pick(surround, "earth", Some(&brush))?;

    // 7x7: surround everywhere, brush in the centre 3x3, one black
    // and one transparent corner.
    let brush_px = [0, 200, 0, 255];
    let surround_px = [120, 80, 40, 255];
    let mut pixels = vec![surround_px; 49];
    for y in 2..5 {
        for x in 2..5 {
            pixels[y * 7 + x] = brush_px;
        }
    }
    pixels[0] = [0, 0, 0, 255];
    pixels[48] = [255, 255, 255, 0];
    let image = RgbaImage::new(7, 7, pixels).ok_or("synthetic image is invalid")?;

    let mut colors = detect_colors(&image, 30, MatchMode::PixelRgb);
    if colors.len() != 3 {
        return Err(format!("expected 3 detected colours, got {}", colors.len()));
    }
    auto_suggest_brushes(
        &mut colors,
        &[
            (brush.clone(), [0, 204, 0]),
            (surround.clone(), [102, 51, 0]),
        ],
    );
    let suggested: Vec<&str> = colors
        .iter()
        .map(|color| color.suggested_brush.as_str())
        .collect();
    if !suggested.contains(&brush.as_str()) || !suggested.contains(&surround.as_str()) {
        return Err(format!("auto-suggest picked {suggested:?}"));
    }
    if !colors.iter().any(|color| color.ignore) {
        return Err("black was not auto-ignored".to_owned());
    }

    let preset = BitmapPreset {
        tolerance: 30,
        offset_x: 100,
        offset_y: 100,
        offset_z: 7,
        colors: colors.clone(),
        ..BitmapPreset::default()
    };
    let loaded = BitmapPreset::from_xml(preset.to_xml().as_bytes())?;
    if loaded.colors.len() != colors.len() || loaded.offset_x != 100 {
        return Err("preset roundtrip lost data".to_owned());
    }

    let mappings: Vec<ColorMapping> = colors.iter().map(DetectedColor::mapping).collect();
    let mut map = Map::default();
    let mut roll = || 0;
    let outcome = convert_bitmap(
        &grounds,
        &mut map,
        &image,
        &mappings,
        BitmapConvertSettings {
            tolerance: 30,
            mode: MatchMode::PixelRgb,
            offset: Position::new(100, 100, 7),
        },
        &mut roll,
    )?;
    if outcome.tiles_placed != 47 || outcome.tiles_skipped != 2 {
        return Err(format!(
            "placed {} skipped {}, expected 47/2",
            outcome.tiles_placed, outcome.tiles_skipped
        ));
    }
    let grounds_placed = map
        .tiles
        .values()
        .filter(|tile| tile.ground.is_some())
        .count();
    let border_items: usize = map
        .tiles
        .values()
        .map(|tile| {
            tile.items
                .iter()
                .filter(|item| grounds.is_border_item(item.id))
                .count()
        })
        .sum();
    let mut history = History::new();
    history.push(outcome.action);
    history.undo(&mut map);
    if !map.tiles.is_empty() {
        return Err(format!("undo left {} tiles", map.tiles.len()));
    }
    history.redo(&mut map);
    let grounds_redone = map
        .tiles
        .values()
        .filter(|tile| tile.ground.is_some())
        .count();
    if grounds_redone != grounds_placed {
        return Err(format!(
            "redo restored {grounds_redone} grounds, expected {grounds_placed}"
        ));
    }
    println!(
        "{}: bitmap-to-map {brush} in {surround}: {} colours detected, \
         {} tiles placed, {} skipped, {border_items} border items, \
         preset roundtrip + undo/redo OK",
        path.display(),
        colors.len(),
        outcome.tiles_placed,
        outcome.tiles_skipped,
    );
    Ok(())
}

/// Borderizes a stride sample of a real map's tiles with the materials'
/// ground brushes and reports how many tiles' border items reproduce
/// exactly. Differences are expected where wall/carpet classification
/// (not ported yet) or hand-placed borders are involved, so this is a
/// diagnostic, not a pass/fail check.
/// Decode a real PNG/BMP/JPEG file, detect its colours and convert
/// it with every non-ignored colour assigned to one ground brush
/// (the GUI panel's flow without an item database to suggest from).
fn bitmap_image_check(
    image_path: &Path,
    materials_path: &Path,
    brush: Option<&str>,
) -> Result<(), String> {
    use rme_core::Position;
    use rme_editor::{
        auto_suggest_brushes, convert_bitmap, decode_image, detect_colors, BitmapConvertSettings,
        DetectedColor, GroundBrushes, History, MatchMode,
    };

    let bytes = fs::read(image_path)
        .map_err(|error| format!("cannot read {}: {error}", image_path.display()))?;
    let image = decode_image(&bytes)
        .map_err(|error| format!("cannot decode {}: {error}", image_path.display()))?;
    let database = rme_data::MaterialsDatabase::load(materials_path).map_err(|e| e.to_string())?;
    let grounds = GroundBrushes::from_materials(&database);
    let brush = match brush {
        Some(name) if grounds.has_brush(name) => name.to_owned(),
        Some(name) => return Err(format!("unknown ground brush: {name}")),
        None if grounds.has_brush("grass") => "grass".to_owned(),
        None => grounds
            .brush_names()
            .next()
            .map(str::to_owned)
            .ok_or("no ground brushes in materials")?,
    };

    let mut colors = detect_colors(&image, 30, MatchMode::PixelRgb);
    auto_suggest_brushes(&mut colors, &[]);
    for color in &mut colors {
        if !color.ignore {
            color.suggested_brush = brush.clone();
        }
    }
    let mappings: Vec<_> = colors.iter().map(DetectedColor::mapping).collect();
    let mut map = Map::default();
    let mut roll = || 0;
    let outcome = convert_bitmap(
        &grounds,
        &mut map,
        &image,
        &mappings,
        BitmapConvertSettings {
            tolerance: 30,
            mode: MatchMode::PixelRgb,
            offset: Position::new(100, 100, 7),
        },
        &mut roll,
    )?;
    if outcome.tiles_placed == 0 {
        return Err("no tiles placed from the image".to_owned());
    }
    let mut history = History::new();
    history.push(outcome.action);
    history.undo(&mut map);
    if !map.tiles.is_empty() {
        return Err(format!("undo left {} tiles", map.tiles.len()));
    }
    println!(
        "{}: decoded {}x{}, {} colours detected, {} tiles placed as {brush}, \
         {} skipped, undo OK",
        image_path.display(),
        image.width,
        image.height,
        colors.len(),
        outcome.tiles_placed,
        outcome.tiles_skipped
    );
    Ok(())
}

fn borderize_check(path: &Path, map_path: &Path) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let engine = rme_editor::GroundBrushes::from_materials(&database);
    let bytes = fs::read(map_path)
        .map_err(|error| format!("cannot read {}: {error}", map_path.display()))?;
    let map = Map::load_bytes(&bytes)
        .map_err(|error| format!("cannot load {}: {error}", map_path.display()))?;

    let sampled: Vec<_> = map
        .tiles
        .iter()
        .filter(|(_, tile)| engine.ground_brush_of_tile(tile).is_some())
        .step_by(997)
        .take(2000)
        .map(|(position, _)| *position)
        .collect();
    let mut borderized = map.clone();
    engine.borderize(&mut borderized, &sampled);

    let mut unchanged = 0usize;
    let mut examples = Vec::new();
    for position in &sampled {
        let before: Vec<u16> = map
            .tiles
            .get(position)
            .map(|tile| tile.items.iter().map(|item| item.id).collect())
            .unwrap_or_default();
        let after: Vec<u16> = borderized
            .tiles
            .get(position)
            .map(|tile| tile.items.iter().map(|item| item.id).collect())
            .unwrap_or_default();
        if before == after {
            unchanged += 1;
        } else if examples.len() < 10 {
            examples.push(format!(
                "  {position} ground {:?}: {before:?} -> {after:?}",
                map.tiles
                    .get(position)
                    .and_then(|tile| tile.ground.as_ref().map(|ground| ground.id))
            ));
        }
    }
    println!(
        "borderize-check {} on {}: {} sampled tiles with known ground brush, {} unchanged, {} changed",
        path.display(),
        map_path.display(),
        sampled.len(),
        unchanged,
        sampled.len() - unchanged
    );
    for example in examples {
        println!("{example}");
    }
    Ok(())
}

/// Whole-map/selection border operations (`Editor::borderizeMap`,
/// `randomizeSelection`, `randomizeMap`) against a real map:
/// borderize-map must stabilise and create no tiles, randomize
/// must keep every redrawn ground in its original brush and preserve
/// action/unique ids.
fn border_ops_check(path: &Path, map_path: &Path) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let engine = rme_editor::GroundBrushes::from_materials(&database);
    let bytes = fs::read(map_path)
        .map_err(|error| format!("cannot read {}: {error}", map_path.display()))?;
    let mut map = Map::load_bytes(&bytes)
        .map_err(|error| format!("cannot load {}: {error}", map_path.display()))?;
    // Tile::update on load: gravel flag derived from items.
    engine.derive_optional_borders(&mut map);

    let mut borderized = map.clone();
    let changed = engine.borderize_map(&mut borderized);
    if borderized.tiles.len() != map.tiles.len() {
        return Err(format!(
            "borderize-map created tiles: {} -> {}",
            map.tiles.len(),
            borderized.tiles.len()
        ));
    }
    // A second pass may still clean up a handful of tiles where the
    // load-derived gravel flag made the first pass emit both the
    // optional and the normal piece (the original has the same
    // corner: flag derived in Tile::update, cleared mid-doBorders);
    // a third pass must be stable.
    let second = engine.borderize_map(&mut borderized);
    let third = engine.borderize_map(&mut borderized);
    if third != 0 {
        return Err(format!(
            "borderize-map not stable: passes changed {changed}, {second}, {third}"
        ));
    }

    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut roll = || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    };
    // Selection randomize on a sample, undone exactly.
    let sampled: Vec<_> = map
        .tiles
        .iter()
        .filter(|(_, tile)| engine.ground_brush_of_tile(tile).is_some())
        .step_by(997)
        .take(2000)
        .map(|(position, _)| *position)
        .collect();
    let mut selected = map.clone();
    let action = engine.randomize(&mut selected, &sampled, &mut roll);
    let selection_changed = action.changes.len();
    let mut history = rme_editor::History::new();
    history.push(action);
    history.undo(&mut selected);
    if selected.tiles != map.tiles {
        return Err("randomize selection undo did not restore the map".to_owned());
    }

    // Whole-map randomize: same brush per tile, aid/uid preserved.
    let mut randomized = map.clone();
    let redrawn = engine.randomize_map(&mut randomized, &mut roll);
    for (position, tile) in &map.tiles {
        let Some(brush) = engine.ground_brush_of_tile(tile) else {
            continue;
        };
        let after = randomized
            .tiles
            .get(position)
            .ok_or_else(|| format!("tile {position} vanished"))?;
        if engine.ground_brush_of_tile(after) != Some(brush) {
            return Err(format!("tile {position} left brush {brush}"));
        }
        let (before_ground, after_ground) = (
            tile.ground.as_ref().expect("brush implies ground"),
            after.ground.as_ref().expect("redrawn ground"),
        );
        if before_ground.action_id() != after_ground.action_id()
            || before_ground.unique_id() != after_ground.unique_id()
        {
            return Err(format!("tile {position} lost action/unique id"));
        }
    }
    println!(
        "border-ops-check {} on {}: {} tiles, borderize-map {} changed (then {}, then 0), \
         randomize selection {} sampled/{} changed (undo ok), randomize-map {} redrawn",
        path.display(),
        map_path.display(),
        map.tiles.len(),
        changed,
        second,
        sampled.len(),
        selection_changed,
        redrawn
    );
    Ok(())
}

/// Copy/cut/paste/delete on the densest 16x16 block of a real map:
/// cut and delete with automagic rebordering and paste (plain and
/// borderized) must all undo back to the exact original tiles, and
/// a plain paste must reproduce the buffered tiles verbatim.
fn copybuffer_check(path: &Path, map_path: &Path) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let ground = rme_editor::GroundBrushes::from_materials(&database);
    let wall = rme_editor::WallBrushes::from_materials(&database);
    let bytes = fs::read(map_path)
        .map_err(|error| format!("cannot read {}: {error}", map_path.display()))?;
    let mut map = Map::load_bytes(&bytes)
        .map_err(|error| format!("cannot load {}: {error}", map_path.display()))?;
    ground.derive_optional_borders(&mut map);
    let original = map.tiles.clone();

    // Densest 16x16 bucket on any floor, as the selection block.
    let mut buckets: std::collections::HashMap<(i32, i32, i32), usize> =
        std::collections::HashMap::new();
    for position in map.tiles.keys() {
        *buckets
            .entry((position.z, position.y / 16, position.x / 16))
            .or_default() += 1;
    }
    let (floor, bucket_y, bucket_x) = buckets
        .iter()
        .max_by_key(|(_, count)| **count)
        .map(|(bucket, _)| *bucket)
        .ok_or("map has no tiles")?;
    let mut selection = rme_editor::Selection::new();
    for position in map.tiles.keys() {
        if position.z == floor && position.y / 16 == bucket_y && position.x / 16 == bucket_x {
            selection.insert(*position);
        }
    }

    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut roll = || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    };
    let mut reborder = |builder: &mut rme_editor::ActionBuilder,
                        map: &mut Map,
                        positions: &[rme_core::Position]| {
        ground.borderize_into(builder, map, positions);
        wall.wallize_into(builder, map, positions, &mut roll);
    };

    // Cut with automagic, undo exactly.
    let mut buffer = rme_editor::CopyBuffer::new();
    let (outcome, action) = buffer
        .cut(&mut map, &selection, floor, true, None, &mut reborder)
        .ok_or("cut found nothing")?;
    let cut_changed = action.changes.len();
    let mut history = rme_editor::History::new();
    history.push(action);
    history.undo(&mut map);
    if map.tiles != original {
        return Err("cut undo did not restore the map".to_owned());
    }

    // Plain paste 64 tiles south-east reproduces the buffer verbatim.
    let corner = buffer.get_position().ok_or("buffer has no corner")?;
    let target = corner.offset(64, 64, 0);
    let action = buffer.paste(&mut map, target, false, None, None);
    for (position, tile) in buffer.tiles() {
        if tile.ground.is_none() {
            continue; // groundless tiles merge instead of replacing
        }
        let pasted = map.tiles.get(&(position - corner + target));
        if pasted != Some(tile) {
            return Err(format!("paste mismatch at {position}"));
        }
    }
    history.push(action);
    history.undo(&mut map);
    if map.tiles != original {
        return Err("paste undo did not restore the map".to_owned());
    }

    // Borderized merge paste, undo exactly.
    let action = buffer.paste(&mut map, target, true, None, Some(&mut reborder));
    let paste_changed = action.changes.len();
    history.push(action);
    history.undo(&mut map);
    if map.tiles != original {
        return Err("borderized paste undo did not restore the map".to_owned());
    }

    // Delete with automagic, undo exactly.
    let (deleted, action) = rme_editor::delete_selection(&mut map, &selection, true, &mut reborder)
        .ok_or("delete found nothing")?;
    history.push(action);
    history.undo(&mut map);
    if map.tiles != original {
        return Err("delete undo did not restore the map".to_owned());
    }

    println!(
        "copybuffer-check {} on {}: block {} tiles/{} items at floor {},          cut {} changed, paste {} changed (borderized merge), delete {} tiles, undo exact",
        path.display(),
        map_path.display(),
        outcome.tiles,
        outcome.items,
        floor,
        cut_changed,
        paste_changed,
        deleted.tiles
    );
    Ok(())
}

/// Resolves the wall brushes from a materials database and, when a
/// brush is named, paints a small building outline with it (plus a
/// normal door in the south wall) and prints the resulting tiles.
/// Headless check of the wall engine against real materials data.
fn wall_check(path: &Path, brush: Option<&str>) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let engine = rme_editor::WallBrushes::from_materials(&database);
    println!(
        "{}: {} files, {} brushes ({} wall), {} wall items, {} load warnings, {} resolve warnings",
        path.display(),
        database.files_loaded,
        database.brushes.len(),
        engine.brush_count(),
        engine.wall_item_count(),
        database.warnings.len(),
        engine.warnings.len()
    );
    for warning in database.warnings.iter().chain(&engine.warnings).take(20) {
        println!("warning: {warning}");
    }
    let Some(brush) = brush else {
        return Ok(());
    };
    if !engine.has_brush(brush) {
        return Err(format!("unknown wall brush: {brush}"));
    }
    println!(
        "{brush}: decoration {}, railing {:?}, is_railing {}, has_pole {}",
        engine.is_decoration(brush),
        engine.railing_of(brush),
        engine.is_railing(brush),
        engine.has_pole(brush)
    );

    // 5x4 outline, door in the middle of the south wall.
    let mut map = Map::default();
    let mut roll = || 0;
    let mut positions = Vec::new();
    for x in 100..=104 {
        positions.push(rme_core::Position::new(x, 100, 7));
        positions.push(rme_core::Position::new(x, 103, 7));
    }
    for y in 101..=102 {
        positions.push(rme_core::Position::new(100, y, 7));
        positions.push(rme_core::Position::new(104, y, 7));
    }
    engine.paint(&mut map, &positions, brush, true, &mut roll);
    let door = rme_core::Position::new(102, 103, 7);
    if engine.can_paint_door(&map, door, rme_data::DoorKind::Normal) {
        engine.paint_door(
            &mut map,
            &[door],
            rme_data::DoorKind::Normal,
            false,
            false,
            &|_| true,
        );
    }
    for y in 100..=103 {
        for x in 100..=104 {
            let items: Vec<String> = map
                .tiles
                .get(&rme_core::Position::new(x, y, 7))
                .map(|tile| tile.items.iter().map(|item| item.id.to_string()).collect())
                .unwrap_or_default();
            print!("[{}] ", items.join(","));
        }
        println!();
    }
    Ok(())
}

/// Wallizes a stride sample of a real map's wall tiles and reports how
/// many keep exactly the same wall item ids. Differences are expected
/// for hand-shaped walls and variants the deterministic roll does not
/// reproduce, so this is a diagnostic, not a pass/fail check.
fn wallize_check(path: &Path, map_path: &Path) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let engine = rme_editor::WallBrushes::from_materials(&database);
    let bytes = fs::read(map_path)
        .map_err(|error| format!("cannot read {}: {error}", map_path.display()))?;
    let map = Map::load_bytes(&bytes)
        .map_err(|error| format!("cannot load {}: {error}", map_path.display()))?;

    let sampled: Vec<_> = map
        .tiles
        .iter()
        .filter(|(_, tile)| engine.tile_has_wall(tile))
        .step_by(29)
        .take(2000)
        .map(|(position, _)| *position)
        .collect();
    let wall_ids = |map: &Map, position: rme_core::Position| {
        let mut ids: Vec<u16> = map
            .tiles
            .get(&position)
            .map(|tile| {
                tile.items
                    .iter()
                    .map(|item| item.id)
                    .filter(|id| engine.is_wall_item(*id))
                    .collect()
            })
            .unwrap_or_default();
        ids.sort_unstable();
        ids
    };
    let mut wallized = map.clone();
    let mut roll = || 0;
    engine.wallize(&mut wallized, &sampled, &mut roll);

    let mut unchanged = 0usize;
    let mut examples = Vec::new();
    for position in &sampled {
        let before = wall_ids(&map, *position);
        let after = wall_ids(&wallized, *position);
        if before == after {
            unchanged += 1;
        } else if examples.len() < 10 {
            examples.push(format!("  {position}: {before:?} -> {after:?}"));
        }
    }
    println!(
        "wallize-check {} on {}: {} sampled wall tiles, {} unchanged, {} changed",
        path.display(),
        map_path.display(),
        sampled.len(),
        unchanged,
        sampled.len() - unchanged
    );
    for example in examples {
        println!("{example}");
    }
    Ok(())
}

/// Paints a small roofed building with a wall brush (door in the
/// south wall), scans it back with the building-walls engine, plans
/// a replacement to another style and commits + undoes it on a copy.
/// Headless check of `building_walls` against real materials data;
/// without an item database wall pieces are assumed blocking.
fn building_check(path: &Path, brush: Option<&str>, target: Option<&str>) -> Result<(), String> {
    use rme_core::{Item, Position};
    use rme_editor::{BuildingScope, BuildingWalls, History, WallBrushes, WallReplacementRequest};
    use std::collections::BTreeSet;

    let database = rme_data::MaterialsDatabase::load(path).map_err(|e| e.to_string())?;
    let walls = WallBrushes::from_materials(&database);
    let engine = BuildingWalls::new(&walls, None);
    let brush = match brush {
        Some(name) => {
            if !walls.has_brush(name) {
                return Err(format!("unknown wall brush: {name}"));
            }
            name.to_owned()
        }
        None => walls
            .brush_names()
            .find(|name| {
                !walls.is_decoration(name)
                    && walls.visible_in_palette(name)
                    && !engine.collect_wall_styles(name).is_empty()
            })
            .ok_or("no visible wall brush with a replacement style")?
            .to_owned(),
    };
    let styles = engine.collect_wall_styles(&brush);
    if styles.is_empty() {
        return Err(format!("{brush} has no replacement styles"));
    }

    // 5x4 outline on the ground floor, ground inside, roof above.
    let mut map = Map::default();
    for x in 100..=104 {
        for y in 100..=103 {
            map.tile_mut(Position::new(x, y, 7)).ground = Some(Item::new(4526));
            map.tile_mut(Position::new(x, y, 6)).ground = Some(Item::new(4526));
        }
    }
    let mut positions = Vec::new();
    for x in 100..=104 {
        positions.push(Position::new(x, 100, 7));
        positions.push(Position::new(x, 103, 7));
    }
    for y in 101..=102 {
        positions.push(Position::new(100, y, 7));
        positions.push(Position::new(104, y, 7));
    }
    let mut roll = || 0;
    walls.paint(&mut map, &positions, &brush, true, &mut roll);
    let door = Position::new(102, 103, 7);
    if walls.can_paint_door(&map, door, rme_data::DoorKind::Normal) {
        walls.paint_door(
            &mut map,
            &[door],
            rme_data::DoorKind::Normal,
            false,
            false,
            &|_| true,
        );
    }

    let origin = Position::new(101, 103, 7);
    let scan = engine.scan(&map, origin, BuildingScope::Room, -1);
    if !scan.is_valid() {
        return Err(format!("building scan from {origin} found no walls"));
    }
    let request_for = |target: &str| WallReplacementRequest {
        target: target.to_owned(),
        floors: BTreeSet::from([7]),
        sources: BTreeSet::from([brush.clone()]),
        include_shared: true,
        replace_railings: true,
        ..WallReplacementRequest::default()
    };
    // First usable style different from the origin (or the named one).
    let candidates: Vec<String> = match target {
        Some(name) => vec![name.to_owned()],
        None => styles
            .iter()
            .map(|style| style.brush.clone())
            .filter(|name| !name.eq_ignore_ascii_case(&brush))
            .collect(),
    };
    let mut chosen = None;
    for candidate in &candidates {
        let plan = engine.plan(&scan, &request_for(candidate));
        if plan.is_usable() && !plan.changes.is_empty() {
            chosen = Some((candidate.clone(), plan));
            break;
        }
    }
    let (target, plan) = chosen
        .ok_or_else(|| format!("no usable replacement style for {brush} among {candidates:?}"))?;

    let mut replaced = map.clone();
    let mut history = History::new();
    history.push(engine.commit(&mut replaced, &plan));
    for change in &plan.changes {
        let applied = replaced
            .tiles
            .get(&change.position)
            .is_some_and(|tile| tile.items.iter().any(|item| item.id == change.to_item));
        if !applied {
            return Err(format!(
                "change {} -> {} at {} did not apply",
                change.from_item, change.to_item, change.position
            ));
        }
    }
    history.undo(&mut replaced);
    if replaced.tiles != map.tiles {
        return Err("undo did not restore the building".to_owned());
    }
    println!(
        "building-check {}: {} styles for {}, scan enclosed={} walls={} unknown={}, \
         {} -> {}: {} walls, {} doors, {} windows, {} missing openings, \
         {} railings ({} changed), {} changes, commit+undo OK",
        path.display(),
        styles.len(),
        brush,
        scan.enclosed,
        scan.wall_count(),
        scan.unknown_walls,
        brush,
        target,
        plan.wall_count,
        plan.door_count,
        plan.window_count,
        plan.missing_openings,
        plan.railing_count,
        plan.railings_changed,
        plan.changes.len()
    );
    Ok(())
}

/// Resolves the carpet brushes from a materials database and, when a
/// brush is named, paints a 3x3 block of it and prints the resulting
/// tiles. Headless check of the carpet engine against real materials.
fn carpet_check(path: &Path, brush: Option<&str>) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let ground = rme_editor::GroundBrushes::from_materials(&database);
    let mut engine = rme_editor::CarpetBrushes::from_materials(&database);
    engine.set_border_items(ground.border_item_ids());
    println!(
        "{}: {} files, {} brushes ({} carpet), {} carpet items, {} load warnings, {} resolve warnings",
        path.display(),
        database.files_loaded,
        database.brushes.len(),
        engine.brush_count(),
        engine.carpet_item_count(),
        database.warnings.len(),
        engine.warnings.len()
    );
    for warning in database.warnings.iter().chain(&engine.warnings).take(20) {
        println!("warning: {warning}");
    }
    let Some(brush) = brush else {
        return Ok(());
    };
    if !engine.has_brush(brush) {
        return Err(format!("unknown carpet brush: {brush}"));
    }
    let mut map = Map::default();
    let mut roll = || 0;
    let positions: Vec<_> = (100..=102)
        .flat_map(|y| (100..=102).map(move |x| rme_core::Position::new(x, y, 7)))
        .collect();
    engine.paint(&mut map, &positions, brush, true, &mut roll);
    print_item_grid(&map, 100..=102, 100..=102);
    Ok(())
}

/// Carpetizes a stride sample of a real map's carpet tiles and
/// reports how many keep exactly the same carpet item ids. Uses the
/// editor's tidy-up mode (ground-border pieces of "(tiny)" carpets
/// are left for borderize, which placed most of them), so the sample
/// mostly exercises real carpets. Differences are expected for
/// hand-shaped carpets and variants the deterministic roll does not
/// reproduce.
fn carpetize_check(path: &Path, map_path: &Path) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let ground = rme_editor::GroundBrushes::from_materials(&database);
    let mut engine = rme_editor::CarpetBrushes::from_materials(&database);
    engine.set_border_items(ground.border_item_ids());
    let map = load_map(map_path)?;
    let sampled: Vec<_> = map
        .tiles
        .iter()
        .filter(|(_, tile)| engine.tile_has_carpet(tile))
        .step_by(29)
        .take(2000)
        .map(|(position, _)| *position)
        .collect();
    let mut shaped = map.clone();
    let mut roll = || 0;
    engine.carpetize(&mut shaped, &sampled, true, None, &mut roll);
    report_shape_check(
        "carpetize-check",
        path,
        map_path,
        &map,
        &shaped,
        &sampled,
        |id| engine.is_carpet_item(id),
    );
    Ok(())
}

/// Resolves the table brushes from a materials database and, when a
/// brush is named, paints a horizontal and a vertical run of it and
/// prints the resulting tiles.
fn table_check(path: &Path, brush: Option<&str>) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let engine = rme_editor::TableBrushes::from_materials(&database);
    println!(
        "{}: {} files, {} brushes ({} table), {} table items, {} load warnings, {} resolve warnings",
        path.display(),
        database.files_loaded,
        database.brushes.len(),
        engine.brush_count(),
        engine.table_item_count(),
        database.warnings.len(),
        engine.warnings.len()
    );
    for warning in database.warnings.iter().chain(&engine.warnings).take(20) {
        println!("warning: {warning}");
    }
    let Some(brush) = brush else {
        return Ok(());
    };
    if !engine.has_brush(brush) {
        return Err(format!("unknown table brush: {brush}"));
    }
    let mut map = Map::default();
    let mut roll = || 0;
    let mut positions: Vec<_> = (100..=104)
        .map(|x| rme_core::Position::new(x, 100, 7))
        .collect();
    positions.extend((102..=104).map(|y| rme_core::Position::new(100, y, 7)));
    engine.paint(&mut map, &positions, brush, &mut roll);
    print_item_grid(&map, 100..=104, 100..=104);
    Ok(())
}

/// Tableizes a stride sample of a real map's table tiles; see
/// `carpetize_check` for the caveats.
fn tableize_check(path: &Path, map_path: &Path) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let engine = rme_editor::TableBrushes::from_materials(&database);
    let map = load_map(map_path)?;
    let sampled: Vec<_> = map
        .tiles
        .iter()
        .filter(|(_, tile)| engine.tile_has_table(tile))
        .step_by(29)
        .take(2000)
        .map(|(position, _)| *position)
        .collect();
    let mut shaped = map.clone();
    let mut roll = || 0;
    engine.tableize(&mut shaped, &sampled, &mut roll);
    report_shape_check(
        "tableize-check",
        path,
        map_path,
        &map,
        &shaped,
        &sampled,
        |id| engine.is_table_item(id),
    );
    Ok(())
}

/// Resolves the doodad brushes from a materials database and, when a
/// brush is named, paints it once at size 0 (single/composite) and
/// reports its size-3 scatter preview. Headless check of the doodad
/// engine against real materials data.
fn doodad_check(path: &Path, brush: Option<&str>, variation: usize) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(path).map_err(|error| error.to_string())?;
    let walls = rme_editor::WallBrushes::from_materials(&database);
    let mut engine = rme_editor::DoodadBrushes::from_materials(&database);
    engine.set_wall_items(walls.wall_item_ids().filter_map(|id| {
        walls
            .wall_brush_of_item(id)
            .map(|name| (id, name.to_owned()))
    }));
    let alternatives: usize = engine
        .brush_names()
        .map(|name| engine.max_variation(name))
        .sum();
    println!(
        "{}: {} files, {} brushes ({} doodad, {} alternatives), {} doodad items, {} load warnings, {} resolve warnings",
        path.display(),
        database.files_loaded,
        database.brushes.len(),
        engine.brush_count(),
        alternatives,
        engine.doodad_item_count(),
        database.warnings.len(),
        engine.warnings.len()
    );
    for warning in database.warnings.iter().chain(&engine.warnings).take(20) {
        println!("warning: {warning}");
    }
    let Some(brush) = brush else {
        return Ok(());
    };
    if !engine.has_brush(brush) {
        return Err(format!("unknown doodad brush: {brush}"));
    }
    let (single, composite, total) = engine.chances(brush, variation);
    let (thickness, ceiling) = engine.thickness(brush);
    println!(
        "{brush}: variations {}, chance single {single} composite {composite} total {total}, thickness {thickness}/{ceiling}, empty {}, smear {}, one-size {}",
        engine.max_variation(brush),
        engine.is_empty(brush, variation),
        engine.can_smear(brush),
        engine.one_size_fits_all(brush)
    );
    // Deterministic LCG roll source for the scatter preview.
    let mut state = 0x2545_f491_u32;
    let mut roll = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 16
    };
    let buffer = engine.preview_buffer(
        brush,
        &rme_editor::DoodadPaintOptions {
            variation,
            size: 3,
            ..rme_editor::DoodadPaintOptions::default()
        },
        &mut roll,
    );
    let objects: usize = buffer.values().map(Vec::len).sum();
    println!(
        "size-3 scatter preview: {} buffer tiles, {} items",
        buffer.len(),
        objects
    );
    let mut map = Map::default();
    let center = rme_core::Position::new(100, 100, 7);
    let mut roll = || 0;
    let (action, border) = engine.paint(
        &mut map,
        center,
        brush,
        &rme_editor::DoodadPaintOptions {
            variation,
            alt: true,
            ..rme_editor::DoodadPaintOptions::default()
        },
        &mut roll,
    );
    println!(
        "paint at {center}: {} tiles changed, {} to re-border",
        action.changes.len(),
        border.len()
    );
    for (position, tile) in &map.tiles {
        let items: Vec<String> = tile.items.iter().map(|item| item.id.to_string()).collect();
        println!("  {position}: [{}]", items.join(","));
    }
    Ok(())
}

fn load_map(map_path: &Path) -> Result<Map, String> {
    let bytes = fs::read(map_path)
        .map_err(|error| format!("cannot read {}: {error}", map_path.display()))?;
    rme_data::IoMap::new()
        .load_map(map_path, &bytes, false)
        .map_err(|error| format!("cannot load {}: {error}", map_path.display()))
}

/// Conversion by extension, like the editor's save: an OTGZ output
/// packs houses/monster/NPC spawns XML into the archive (zones are
/// dropped, as in the original); an OTBM output writes the external
/// XML files next to it; a legacy OTMM output carries houses/spawns
/// inline and drops zones/waypoints/external filenames. The result is
/// reloaded and compared before reporting success.
fn convert(input: &Path, output: &Path) -> Result<(), String> {
    if input == output {
        return Err("input and output paths must differ".to_owned());
    }
    let mut map = load_map_full(input)?;
    if is_otmm_path(input) && !is_otmm_path(output) {
        // OTMM has no external filenames; name the XML files after the
        // output map so houses/spawns survive the OTBM/OTGZ save.
        let stem = output
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "map".to_owned());
        if !map.houses.is_empty() && map.house_file.is_none() {
            map.house_file = Some(format!("{stem}-house.xml").into_bytes());
        }
        if !map.monster_spawns.is_empty() && map.spawn_monster_file.is_none() {
            map.spawn_monster_file = Some(format!("{stem}-monster.xml").into_bytes());
        }
        if !map.npc_spawns.is_empty() && map.spawn_npc_file.is_none() {
            map.spawn_npc_file = Some(format!("{stem}-npc.xml").into_bytes());
        }
    }
    if !is_otmm_path(output) {
        map.identifier = *b"OTBM";
    }
    let mut expected = map.clone();
    if is_otmm_path(output) {
        if !map.zones.is_empty() || !map.waypoints.is_empty() {
            println!(
                "warning: OTMM does not store zones/waypoints; {} zone and {} waypoint definitions dropped",
                map.zones.len(),
                map.waypoints.len()
            );
        }
        if map.descriptions.len() > 1 {
            println!("warning: OTMM stores one description; extras dropped");
        }
        let saved = map.save_otmm_bytes();
        fs::write(output, &saved)
            .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
        println!("wrote {} ({} bytes)", output.display(), saved.len());
        expected = Map::load_otmm_bytes(&saved)
            .map_err(|error| format!("saved OTMM does not load again: {error}"))?;
        if expected.save_otmm_bytes() != saved {
            return Err("OTMM roundtrip is not byte-stable".to_owned());
        }
    } else if rme_data::is_otgz_path(output) {
        if !map.zones.is_empty() {
            println!(
                "warning: OTGZ does not store zones; {} zone definitions dropped",
                map.zones.len()
            );
        }
        expected.identifier = *b"OTBM";
        expected.zones.clear();
        if is_otmm_path(input) {
            expected.tiles.retain(|_, tile| !tile.is_empty());
        }
        let archive =
            rme_data::save_otgz(&map).map_err(|error| format!("cannot save OTGZ: {error}"))?;
        fs::write(output, &archive)
            .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
        println!("wrote {} ({} bytes)", output.display(), archive.len());
    } else {
        if is_otmm_path(input) {
            expected.identifier = *b"OTBM";
            // OTBM does not store empty (spawn-centre) tiles.
            expected.tiles.retain(|_, tile| !tile.is_empty());
        }
        let saved = map.save_bytes();
        fs::write(output, &saved)
            .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
        if let Some(dir) = output.parent() {
            rme_data::external::save_external_files(&map, dir)
                .map_err(|error| format!("cannot write external XML: {error}"))?;
        }
        println!("wrote {} ({} bytes)", output.display(), saved.len());
    }
    let reloaded = load_map_full(output)?;
    if !is_otmm_path(output) && !rme_data::is_otgz_path(output) {
        // Reloading an OTBM assigns `<stem>-house.xml`-style
        // defaults for external files that fail to load; the
        // expected map takes the same names.
        expected.house_file = reloaded.house_file.clone();
        expected.zone_file = reloaded.zone_file.clone();
        expected.spawn_monster_file = reloaded.spawn_monster_file.clone();
        expected.spawn_npc_file = reloaded.spawn_npc_file.clone();
    }
    if !expected.semantic_eq(&reloaded) {
        return Err("converted map does not match the input semantically".to_owned());
    }
    println!(
        "OK convert: {} tiles, {} houses, {} monster spawn areas, {} NPC spawn areas",
        reloaded.tile_count(),
        reloaded.houses.len(),
        reloaded.monster_spawns.len(),
        reloaded.npc_spawns.len()
    );
    Ok(())
}

fn print_item_grid(
    map: &Map,
    xs: std::ops::RangeInclusive<i32>,
    ys: std::ops::RangeInclusive<i32>,
) {
    for y in ys {
        for x in xs.clone() {
            let items: Vec<String> = map
                .tiles
                .get(&rme_core::Position::new(x, y, 7))
                .map(|tile| tile.items.iter().map(|item| item.id.to_string()).collect())
                .unwrap_or_default();
            print!("[{}] ", items.join(","));
        }
        println!();
    }
}

fn report_shape_check(
    label: &str,
    path: &Path,
    map_path: &Path,
    map: &Map,
    shaped: &Map,
    sampled: &[rme_core::Position],
    is_piece: impl Fn(u16) -> bool,
) {
    let piece_ids = |map: &Map, position: rme_core::Position| {
        let mut ids: Vec<u16> = map
            .tiles
            .get(&position)
            .map(|tile| {
                tile.items
                    .iter()
                    .map(|item| item.id)
                    .filter(|id| is_piece(*id))
                    .collect()
            })
            .unwrap_or_default();
        ids.sort_unstable();
        ids
    };
    let mut unchanged = 0usize;
    let mut examples = Vec::new();
    for &position in sampled {
        let before = piece_ids(map, position);
        let after = piece_ids(shaped, position);
        if before == after {
            unchanged += 1;
        } else if examples.len() < 10 {
            examples.push(format!("  {position}: {before:?} -> {after:?}"));
        }
    }
    println!(
        "{label} {} on {}: {} sampled tiles, {} unchanged, {} changed",
        path.display(),
        map_path.display(),
        sampled.len(),
        unchanged,
        sampled.len() - unchanged
    );
    for example in examples {
        println!("{example}");
    }
}

/// Build the item database the way the editor loads it
/// (appearances/OTB, then items.xml, then materials metaitems/raw
/// tilesets) and exercise the RAW brush against it.
fn item_check(
    path: &Path,
    items_xml: Option<&Path>,
    materials: Option<&Path>,
) -> Result<(), String> {
    use rme_core::Position;
    use rme_editor::{paint_raw, undraw_raw, RawBrushOptions};

    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut database = match name.as_str() {
        "items.otb" => {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            rme_data::ItemDatabase::from_otb(&otb)
        }
        _ => {
            let appearances = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            rme_data::ItemDatabase::from_appearances(&appearances)
        }
    };
    println!(
        "{}: {} item types (max id {}), {} warnings",
        path.display(),
        database.len(),
        database.max_id(),
        database.warnings.len()
    );
    for warning in database.warnings.iter().take(10) {
        println!("warning: {warning}");
    }
    if let Some(items_xml) = items_xml {
        let bytes = fs::read(items_xml)
            .map_err(|error| format!("cannot read {}: {error}", items_xml.display()))?;
        let entries = rme_data::parse_items_xml(&bytes).map_err(|error| error.to_string())?;
        database
            .apply_items_xml(&entries)
            .map_err(|error| format!("{}: {error}", items_xml.display()))?;
        println!("{}: {} entries applied", items_xml.display(), entries.len());
    }
    if let Some(materials) = materials {
        let materials_db =
            rme_data::MaterialsDatabase::load(materials).map_err(|e| e.to_string())?;
        let missing = database.apply_materials(&materials_db);
        let others = database.others_tileset();
        println!(
            "{}: {} metaitems, {} raw-range ids without a type, {} items in Others",
            materials.display(),
            materials_db.metaitem_ids.len(),
            missing,
            others.len()
        );
    }
    let count = |predicate: &dyn Fn(&rme_data::ItemType) -> bool| {
        database.iter().filter(|item| predicate(item)).count()
    };
    println!(
        "grounds {}, containers {}, doors {}, teleports {}, depots {},          splashes {}, fluids {}, stackable {}, always-on-bottom {},          named {}, metaitems {}",
        count(&|item| item.is_ground_tile()),
        count(&|item| item.is_container()),
        count(&|item| item.is_door()),
        count(&|item| item.is_teleport()),
        count(&|item| item.is_depot()),
        count(&|item| item.is_splash()),
        count(&|item| item.is_fluid_container()),
        count(&|item| item.stackable),
        count(&|item| item.always_on_bottom),
        count(&|item| !item.name.is_empty()),
        count(&|item| item.is_metaitem),
    );
    // RAW brush self-test on real types: paint a ground, paint two
    // order-2 bottom pieces (Simone keeps one), undraw both.
    let position = Position::new(100, 100, 7);
    let mut map = Map::default();
    if let Some(ground) = database.iter().find(|item| item.is_ground_tile()) {
        let ground_id = ground.id;
        paint_raw(
            &mut map,
            &[position],
            &database,
            ground_id,
            &RawBrushOptions::default(),
        )
        .ok_or("raw paint of a ground type failed")?;
        if map.tiles[&position].ground.as_ref().map(|g| g.id) != Some(ground_id) {
            return Err("raw ground paint did not set the ground".to_owned());
        }
        println!("raw ground: {}", ground.raw_brush_name());
    }
    let bottoms: Vec<u16> = database
        .iter()
        .filter(|item| {
            item.always_on_bottom && item.always_on_top_order == 2 && !item.is_ground_tile()
        })
        .take(2)
        .map(|item| item.id)
        .collect();
    if bottoms.len() == 2 {
        for id in &bottoms {
            paint_raw(
                &mut map,
                &[position],
                &database,
                *id,
                &RawBrushOptions::default(),
            )
            .ok_or("raw paint of a bottom type failed")?;
        }
        let items = &map.tiles[&position].items;
        if items.len() != 1 || items[0].id != bottoms[1] {
            return Err(format!(
                "Simone raw paint kept {:?}, expected only {}",
                items.iter().map(|item| item.id).collect::<Vec<_>>(),
                bottoms[1]
            ));
        }
        undraw_raw(&mut map, &[position], &database, bottoms[1]).ok_or("raw undraw failed")?;
        if !map.tiles[&position].items.is_empty() {
            return Err("raw undraw left items behind".to_owned());
        }
        println!(
            "raw bottom (Simone): {} replaced {}",
            database.get(bottoms[1]).unwrap().raw_brush_name(),
            database.get(bottoms[0]).unwrap().raw_brush_name()
        );
    }
    println!("item-check OK");
    Ok(())
}

/// Every item on the map (ground, items, container contents) rendered
/// as property rows and rebuilt from them must come back identical —
/// the Browse Field / Item Properties roundtrip on real data. Also
/// reports attribute kinds, duplicate house door ids and,
/// with an item database, the type-derived property controls.
fn properties_check(
    path: &Path,
    items_path: Option<&Path>,
    items_xml_path: Option<&Path>,
) -> Result<(), String> {
    use rme_core::{Item, ItemAttribute};
    use rme_editor::{
        apply_property_rows, duplicate_door_positions, liquid_choices, property_controls,
        property_rows,
    };

    // Optional item database: classification decides which
    // specialised controls each item on the map would get.
    let mut database = rme_data::ItemDatabase::new();
    if let Some(items) = items_path {
        let bytes = fs::read(items).map_err(|e| format!("{}: {e}", items.display()))?;
        if items.file_name().is_some_and(|name| name == "items.otb") {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let parsed = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_appearances(&parsed);
        }
        if let Some(items_xml) = items_xml_path {
            let bytes = fs::read(items_xml).map_err(|e| format!("{}: {e}", items_xml.display()))?;
            let entries = rme_data::parse_items_xml(&bytes).map_err(|e| e.to_string())?;
            database
                .apply_items_xml(&entries)
                .map_err(|e| e.to_string())?;
        }
    }

    // items, with rows, aid/uid, doors, teleports, attribute maps;
    // controls: door, depot, teleport, liquid, container, named,
    // door-type without a door-id attribute.
    fn walk(
        item: &Item,
        is_house_tile: bool,
        database: &rme_data::ItemDatabase,
        counts: &mut [usize; 6],
        controls: &mut [usize; 7],
    ) -> Result<(), String> {
        let rows = property_rows(item);
        let rebuilt = apply_property_rows(item, &rows)?;
        if rebuilt != *item {
            return Err(format!(
                "item {} changed through property rows: {item:?} -> {rebuilt:?}",
                item.id
            ));
        }
        counts[0] += 1;
        if !rows.is_empty() {
            counts[1] += 1;
        }
        for attribute in &item.attributes {
            match attribute {
                ItemAttribute::ActionId(_) | ItemAttribute::UniqueId(_) => counts[2] += 1,
                ItemAttribute::HouseDoorId(_) => counts[3] += 1,
                ItemAttribute::TeleportDestination(_) => counts[4] += 1,
                ItemAttribute::AttributeMap(_) => counts[5] += 1,
                _ => {}
            }
        }
        let item_type = database.get(item.id);
        let derived = property_controls(item, item_type, is_house_tile);
        if let Some(door) = derived.door {
            controls[0] += 1;
            if door.enabled != is_house_tile {
                return Err(format!(
                    "item {}: door control enabled off house tile",
                    item.id
                ));
            }
            if item_type.is_some_and(|item_type| item_type.is_door())
                && !item
                    .attributes
                    .iter()
                    .any(|attribute| matches!(attribute, ItemAttribute::HouseDoorId(_)))
            {
                controls[6] += 1;
            }
        }
        if derived.depot.is_some() {
            controls[1] += 1;
        }
        if derived.teleport.is_some() {
            controls[2] += 1;
        }
        if let Some(liquid) = derived.liquid {
            controls[3] += 1;
            let choices = liquid_choices(liquid.fluid_container, liquid.value);
            if !choices.iter().any(|(id, _)| *id == liquid.value) && liquid.value != 0 {
                // Unknown liquids ride the appended "Unknown" (0)
                // entry; anything else must be selectable.
                if !choices.iter().any(|(_, name)| *name == "Unknown") {
                    return Err(format!(
                        "item {}: liquid {} not in choice list",
                        item.id, liquid.value
                    ));
                }
            }
        }
        if let Some(volume) = derived.container_volume {
            controls[4] += 1;
            if usize::from(volume) < item.children.len() {
                return Err(format!(
                    "item {}: container volume {volume} below {} children",
                    item.id,
                    item.children.len()
                ));
            }
        }
        if derived.name.is_some() {
            controls[5] += 1;
        }
        for child in &item.children {
            walk(child, is_house_tile, database, counts, controls)?;
        }
        Ok(())
    }

    let map = load_map_full(path)?;
    let mut counts = [0usize; 6];
    let mut controls = [0usize; 7];
    for tile in map.tiles.values() {
        let is_house_tile = tile.house_id.is_some();
        if let Some(ground) = &tile.ground {
            walk(ground, is_house_tile, &database, &mut counts, &mut controls)?;
        }
        for item in &tile.items {
            walk(item, is_house_tile, &database, &mut counts, &mut controls)?;
        }
    }
    let mut duplicate_doors = 0usize;
    for (position, tile) in &map.tiles {
        if let Some(house_id) = tile.house_id {
            for (index, item) in tile.items.iter().enumerate() {
                for attribute in &item.attributes {
                    if let ItemAttribute::HouseDoorId(door_id) = attribute {
                        duplicate_doors += duplicate_door_positions(
                            &map,
                            house_id,
                            *door_id,
                            Some((*position, rme_editor::ItemSlot::Item(index))),
                        )
                        .len();
                    }
                }
            }
        }
    }
    println!(
        "properties-check {}: {} items ({} with attributes, {} aid/uid, {} house doors, {} teleports, {} attribute maps), {} duplicate door positions, row roundtrip OK",
        path.display(),
        counts[0],
        counts[1],
        counts[2],
        counts[3],
        counts[4],
        counts[5],
        duplicate_doors
    );
    println!(
        "controls ({} item types{}): {} door ({} door-type without door-id), {} depot, {} teleport, {} liquid, {} container, {} named",
        database.len(),
        if items_xml_path.is_some() {
            " + items.xml"
        } else {
            ""
        },
        controls[0],
        controls[6],
        controls[1],
        controls[2],
        controls[3],
        controls[4],
        controls[5]
    );
    Ok(())
}

/// Exercises find/replace on a real map, in memory only: counts the
/// `from` id (ground, items and container contents), replaces it
/// with `to` under the default limit and without one, checks the
/// totals, a save/load roundtrip of the replaced map, and undo back
/// to semantic equality with the original. Without explicit ids the
/// most frequent item id on the map is replaced by id + 1.
/// Edit-menu searches on a real map (`SearchItems`,
/// `SearchDuplicatedItems`, `SearchWallsUponWalls`,
/// `OnSearchForMonster`, result export): counts per flag with the
/// everything-superset invariant, duplicated/walls tile counts
/// (walls need materials for the wall classification and an item
/// database for block-missiles/doors), and the most common monster
/// found back by name.
fn search_check(
    path: &Path,
    materials_path: Option<&Path>,
    items_path: Option<&Path>,
) -> Result<(), String> {
    use rme_editor::{
        export_search_results, find_duplicated_tiles, find_monsters, find_stuff,
        find_walls_upon_walls, SearchScope, StuffSearch, WallBrushes,
    };
    use std::collections::HashMap;

    let map = load_map_full(path)?;
    let mut database = rme_data::ItemDatabase::new();
    if let Some(items) = items_path {
        let bytes = fs::read(items).map_err(|e| format!("{}: {e}", items.display()))?;
        if items.file_name().is_some_and(|name| name == "items.otb") {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let parsed = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_appearances(&parsed);
        }
    }
    let database = (!database.is_empty()).then_some(&database);
    let walls = match materials_path {
        Some(materials) => {
            let database =
                rme_data::MaterialsDatabase::load(materials).map_err(|error| error.to_string())?;
            Some(WallBrushes::from_materials(&database))
        }
        None => None,
    };

    let count =
        |search: StuffSearch| find_stuff(&map, search, SearchScope::WholeMap, database).len();
    let everything = count(StuffSearch::everything());
    let unique = count(StuffSearch {
        unique: true,
        ..StuffSearch::default()
    });
    let action = count(StuffSearch {
        action: true,
        ..StuffSearch::default()
    });
    let container = count(StuffSearch {
        container: true,
        ..StuffSearch::default()
    });
    let writeable = count(StuffSearch {
        writeable: true,
        ..StuffSearch::default()
    });
    if everything < unique.max(action).max(container).max(writeable) {
        return Err(format!(
            "everything ({everything}) smaller than a single-flag search ({unique}/{action}/{container}/{writeable})"
        ));
    }
    let duplicated = find_duplicated_tiles(&map, SearchScope::WholeMap, database);
    let is_wall = |id: u16| walls.as_ref().is_some_and(|walls| walls.is_wall_item(id));
    let walls_upon = find_walls_upon_walls(&map, SearchScope::WholeMap, database, &is_wall);

    let mut monster_counts: HashMap<String, usize> = HashMap::new();
    for area in &map.monster_spawns {
        for creature in &area.creatures {
            *monster_counts.entry(creature.name.clone()).or_default() += 1;
        }
    }
    let (monster_name, monster_total) = monster_counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .unwrap_or_default();
    let monster_found = find_monsters(&map, &monster_name, 0).hits.len();
    if monster_found != monster_total {
        return Err(format!(
            "find monster {monster_name:?}: {monster_found} hits, want {monster_total}"
        ));
    }
    let export = export_search_results(
        &duplicated
            .iter()
            .map(|position| ("Duplicated items".to_owned(), *position))
            .collect::<Vec<_>>(),
        env!("CARGO_PKG_VERSION"),
    );
    if export.lines().count() != duplicated.len() + 3 {
        return Err("export line count does not match result count".to_owned());
    }
    println!(
        "search-check {}: everything {everything} (unique {unique}, action {action}, container {container}, writeable {writeable}), duplicated {} tiles, walls-upon-walls {} tiles, monster {monster_name:?} x{monster_found}, export OK",
        path.display(),
        duplicated.len(),
        walls_upon.len(),
    );
    Ok(())
}

/// Exercises the Edit → Tools / Map → Cleanup / Select monster
/// operations on a real map, each on its own clone, in memory
/// only: removal counts, idempotence (a second run removes
/// nothing) for every operation, and exact undo of the
/// empty-spawn actions. Corpses need materials (the `Corpses`
/// tileset) and invalid-item cleanup needs an item database;
/// without them those two report `n/a` instead of a misleading
/// zero. The unreachable scan is timed: it must stay fast on a
/// canary-scale map (bucketed reachable set, no per-tile box
/// scan over the tile map).
fn cleanup_check(
    path: &Path,
    materials_path: Option<&Path>,
    items_path: Option<&Path>,
) -> Result<(), String> {
    use rme_editor::{
        clean_invalid_items, clear_invalid_house_tiles, count_monsters_on_selection,
        edit_monster_spawn_time, remove_corpses, remove_duplicated_items,
        remove_empty_monster_spawns, remove_empty_npc_spawns, remove_items_by_id,
        remove_monsters_on_selection, remove_unreachable_tiles, History, SearchScope, Selection,
    };
    use std::collections::HashMap;

    let map = load_map_full(path)?;
    let mut database = rme_data::ItemDatabase::new();
    if let Some(items) = items_path {
        let bytes = fs::read(items).map_err(|e| format!("{}: {e}", items.display()))?;
        if items.file_name().is_some_and(|name| name == "items.otb") {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let parsed = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_appearances(&parsed);
        }
    }
    let database = (!database.is_empty()).then_some(&database);
    let materials = match materials_path {
        Some(materials) => {
            Some(rme_data::MaterialsDatabase::load(materials).map_err(|error| error.to_string())?)
        }
        None => None,
    };

    let check_idempotent = |name: &str, first: usize, second: usize| -> Result<(), String> {
        if second != 0 {
            return Err(format!(
                "{name}: second run removed {second} after removing {first} (not idempotent)"
            ));
        }
        Ok(())
    };

    // Remove items by id: the most frequent ground/top-level id.
    let mut id_counts: HashMap<u16, usize> = HashMap::new();
    for tile in map.tiles.values() {
        if let Some(ground) = &tile.ground {
            *id_counts.entry(ground.id).or_default() += 1;
        }
        for item in &tile.items {
            *id_counts.entry(item.id).or_default() += 1;
        }
    }
    let (remove_id, _) = id_counts
        .into_iter()
        .filter(|(id, _)| *id != 0)
        .max_by_key(|(_, count)| *count)
        .unwrap_or((0, 0));
    let mut clone = map.clone();
    let (_, removed_by_id) = remove_items_by_id(&mut clone, SearchScope::WholeMap, remove_id);
    let (_, again) = remove_items_by_id(&mut clone, SearchScope::WholeMap, remove_id);
    check_idempotent("remove items by id", removed_by_id, again)?;

    // Corpses (materials-gated).
    let corpses = match &materials {
        Some(materials) => {
            let mut clone = map.clone();
            let (_, removed) = remove_corpses(&mut clone, materials, database);
            let (_, again) = remove_corpses(&mut clone, materials, database);
            check_idempotent("remove corpses", removed, again)?;
            removed.to_string()
        }
        None => "n/a".to_owned(),
    };

    // Unreachable tiles, timed.
    let mut clone = map.clone();
    let started = std::time::Instant::now();
    let (_, unreachable) = remove_unreachable_tiles(&mut clone, database);
    let unreachable_ms = started.elapsed().as_millis();
    let (_, again) = remove_unreachable_tiles(&mut clone, database);
    check_idempotent("remove unreachable tiles", unreachable, again)?;

    // Duplicated items.
    let mut clone = map.clone();
    let (_, duplicated) = remove_duplicated_items(&mut clone, SearchScope::WholeMap, database);
    let (_, again) = remove_duplicated_items(&mut clone, SearchScope::WholeMap, database);
    check_idempotent("remove duplicated items", duplicated, again)?;

    // Empty spawns, with exact undo.
    let empty_spawns = |npc: bool| -> Result<usize, String> {
        let mut clone = map.clone();
        let (action, removed) = if npc {
            remove_empty_npc_spawns(&mut clone)
        } else {
            remove_empty_monster_spawns(&mut clone)
        };
        let (_, again) = if npc {
            remove_empty_npc_spawns(&mut clone)
        } else {
            remove_empty_monster_spawns(&mut clone)
        };
        check_idempotent("remove empty spawns", removed, again)?;
        let mut history = History::new();
        history.push(action);
        if removed > 0 && (history.undo(&mut clone).is_none() || !clone.semantic_eq(&map)) {
            return Err("empty-spawn undo did not restore the map".to_owned());
        }
        Ok(removed)
    };
    let empty_monster_spawns = empty_spawns(false)?;
    let empty_npc_spawns = empty_spawns(true)?;

    // Clear invalid houses.
    let mut clone = map.clone();
    let outcome = clear_invalid_house_tiles(&mut clone);
    let again = clear_invalid_house_tiles(&mut clone);
    if again.houses_removed != 0 || again.tiles_cleared != 0 {
        return Err(format!(
            "clear invalid houses: second run removed {} houses / {} tiles",
            again.houses_removed, again.tiles_cleared
        ));
    }

    // Cleanup invalid items (database-gated).
    let invalid_items = match database {
        Some(database) => {
            let mut clone = map.clone();
            let (_, removed) = clean_invalid_items(&mut clone, database);
            let (_, again) = clean_invalid_items(&mut clone, database);
            check_idempotent("clean invalid items", removed, again)?;
            removed.to_string()
        }
        None => "n/a".to_owned(),
    };

    // Monster selection tools over a selection holding every
    // monster's tile: count == edit == remove == total creatures.
    let mut selection = Selection::new();
    let mut total_creatures = 0usize;
    for area in &map.monster_spawns {
        for creature in &area.creatures {
            selection.insert(creature.position(area.center));
            total_creatures += 1;
        }
    }
    let (counted, _) = count_monsters_on_selection(&map, &selection);
    let mut clone = map.clone();
    let (_, updated) = edit_monster_spawn_time(&mut clone, &selection, 120);
    let (_, removed_monsters) = remove_monsters_on_selection(&mut clone, &selection);
    if counted != total_creatures
        || updated != total_creatures
        || removed_monsters != total_creatures
    {
        return Err(format!(
            "monster selection tools: counted {counted}, updated {updated}, removed {removed_monsters}, want {total_creatures} each"
        ));
    }

    println!(
        "cleanup-check {}: {} tiles, remove id {remove_id} x{removed_by_id}, corpses {corpses}, unreachable {unreachable} tiles ({unreachable_ms} ms), duplicated {duplicated}, empty spawns {empty_monster_spawns} monster/{empty_npc_spawns} npc (undo exact), invalid houses {} removed/{} tiles cleared, invalid items {invalid_items}, monsters {total_creatures} counted/updated/removed, idempotent OK",
        path.display(),
        map.tiles.len(),
        outcome.houses_removed,
        outcome.tiles_cleared,
    );
    Ok(())
}

/// Map menu check: statistics invariants and rendered shape,
/// towns/properties drafts roundtripping on clones (untouched
/// properties stay lossless, an edited header survives
/// save/load), add/remove town restoring the list, and removal
/// of a town with houses refused where such a town exists.
fn map_check(path: &Path, items_path: Option<&Path>) -> Result<(), String> {
    use rme_editor::{map_statistics, MapProperties, TownsDraft};

    let map = load_map_full(path)?;
    let mut database = rme_data::ItemDatabase::new();
    if let Some(items) = items_path {
        let bytes = fs::read(items).map_err(|e| format!("{}: {e}", items.display()))?;
        if items.file_name().is_some_and(|name| name == "items.otb") {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let parsed = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            database = rme_data::ItemDatabase::from_appearances(&parsed);
        }
    }
    let database = (!database.is_empty()).then_some(&database);

    let stats = map_statistics(&map, database);
    if stats.walkable_tile_count + stats.blocking_tile_count != stats.tile_count
        || stats.detailed_tile_count > stats.tile_count
        || stats.loose_item_count > stats.item_count
        || stats.town_count != map.towns.len() as u64
        || stats.house_count != map.houses.len() as u64
        || stats.monster_count
            != map
                .monster_spawns
                .iter()
                .map(|area| area.creatures.len() as u64)
                .sum::<u64>()
    {
        return Err(format!("statistics invariants broken: {stats:?}"));
    }
    let text = stats.render("4.0.0 BETA");
    if !text.starts_with("Map statistics for the map \"")
        || !text.contains("\tTile data:\n")
        || !text.ends_with("Generated by Canary's Map Editor version 4.0.0 BETA\n")
    {
        return Err("statistics text shape broken".to_owned());
    }

    // Towns draft: untouched apply is identity, add+remove
    // restores, a town with houses cannot be removed.
    let mut clone = map.clone();
    TownsDraft::from_map(&map).apply(&mut clone);
    let mut sorted = map.clone();
    sorted.towns.sort_by_key(|town| town.id);
    if !clone.semantic_eq(&sorted) {
        return Err("untouched towns draft changed the map".to_owned());
    }
    let mut draft = TownsDraft::from_map(&map);
    let added = draft.add();
    draft.remove(&map, added)?;
    if draft.towns != map.towns {
        return Err("add+remove town did not restore the list".to_owned());
    }
    if let Some(index) = draft
        .towns
        .iter()
        .position(|town| map.houses.iter().any(|house| house.town_id == town.id))
    {
        if draft.remove(&map, index).is_ok() {
            return Err("removed a town that still has houses".to_owned());
        }
    }

    // Properties draft: untouched apply keeps the header (the
    // external filenames become explicit empty tags where the
    // file had none, as the original always writes them); an
    // edited header survives save/load.
    let draft = MapProperties::from_map(&map);
    let mut clone = map.clone();
    if draft.apply(&mut clone) {
        return Err("untouched properties draft changed the version".to_owned());
    }
    if clone.descriptions != map.descriptions
        || clone.width != map.width.clamp(256, 65_000)
        || clone.height != map.height.clamp(256, 65_000)
    {
        return Err("untouched properties draft changed the header".to_owned());
    }
    let mut edited = draft.clone();
    edited.description = "map-check".to_owned();
    edited.otbm_version = 5;
    let mut clone = map.clone();
    if !edited.apply(&mut clone) && map.otbm_version != 5 {
        return Err("edited properties draft did not change the version".to_owned());
    }
    let reloaded =
        Map::load_bytes(&clone.to_document().serialize()).map_err(|error| error.to_string())?;
    if reloaded.descriptions != clone.descriptions
        || reloaded.otbm_version != clone.otbm_version
        || reloaded.width != clone.width
        || reloaded.height != clone.height
        || reloaded.towns.len() != clone.towns.len()
    {
        return Err("edited header did not survive save/load".to_owned());
    }

    println!(
        "map-check {}: {} tiles ({} walkable, {} detailed), {} items ({} loose, {} depots, {} containers), {} monsters/{} spawns, {} npcs/{} spawns, {} towns, {} houses ({} housetiles), largest town {:?}, largest house {:?}, drafts OK{}",
        path.display(),
        stats.tile_count,
        stats.walkable_tile_count,
        stats.detailed_tile_count,
        stats.item_count,
        stats.loose_item_count,
        stats.depot_count,
        stats.container_count,
        stats.monster_count,
        stats.monster_spawn_count,
        stats.npc_count,
        stats.npc_spawn_count,
        stats.town_count,
        stats.house_count,
        stats.house_tile_count,
        stats.largest_town,
        stats.largest_house,
        if database.is_none() {
            " (no item database: default classification)"
        } else {
            ""
        },
    );
    Ok(())
}

/// Import Map check on a real map: import the map into a clone of
/// itself at a small offset under every house import type, requiring
/// tile accounting (merged + discarded = imported), the per-type
/// town/house counts, and a save/load roundtrip of the merged map
/// (modulo empty tiles, which OTBM does not store).
fn import_check(path: &Path) -> Result<(), String> {
    use rme_core::Position;
    use rme_editor::{import_map, ImportMapOptions, ImportType};

    let map = load_map_full(path)?;
    let offset = Position::new(10, 10, 0);
    let mut summary = Vec::new();
    for houses in [
        ImportType::SmartMerge,
        ImportType::Merge,
        ImportType::Insert,
        ImportType::Dont,
    ] {
        let mut merged = map.clone();
        let outcome = import_map(
            &mut merged,
            map.clone(),
            ImportMapOptions {
                offset,
                houses,
                monster_spawns: ImportType::Merge,
                npc_spawns: ImportType::Merge,
            },
            &mut || true,
        );
        if outcome.merged_tiles + outcome.discarded_tiles != map.tile_count() {
            return Err(format!(
                "{houses:?}: merged {} + discarded {} != {} imported tiles",
                outcome.merged_tiles,
                outcome.discarded_tiles,
                map.tile_count()
            ));
        }
        // Self-import: smart merge/merge match every town and house,
        // insert adds all of them renumbered, don't adds none.
        let (towns, houses_added) = match houses {
            ImportType::Insert => (map.towns.len(), map.houses.len()),
            _ => (0, 0),
        };
        if outcome.towns_added != towns || outcome.houses_added != houses_added {
            return Err(format!(
                "{houses:?}: added {} towns / {} houses, expected {towns} / {houses_added}",
                outcome.towns_added, outcome.houses_added
            ));
        }
        if outcome.monster_spawns_added != map.monster_spawns.len()
            || outcome.npc_spawns_added != map.npc_spawns.len()
        {
            return Err(format!("{houses:?}: spawn areas not all installed"));
        }
        let mut stripped = merged.clone();
        stripped.tiles.retain(|_, tile| !tile.is_empty());
        let reloaded = Map::load_bytes(&stripped.save_bytes())
            .map_err(|error| format!("{houses:?}: reload merged map: {error}"))?;
        // Houses/spawns/waypoints live in external XML, not OTBM;
        // compare the OTBM-carried parts.
        if reloaded.tiles.len() != stripped.tiles.len()
            || reloaded.towns.len() != stripped.towns.len()
            || reloaded.width != stripped.width
            || reloaded.height != stripped.height
        {
            return Err(format!("{houses:?}: merged map did not roundtrip"));
        }
        summary.push(format!(
            "{houses:?}: {} merged, {} discarded, +{} towns, +{} houses",
            outcome.merged_tiles,
            outcome.discarded_tiles,
            outcome.towns_added,
            outcome.houses_added
        ));
    }
    println!(
        "import-check {}: {} tiles, {} towns, {} houses, offset {offset}; {}",
        path.display(),
        map.tile_count(),
        map.towns.len(),
        map.houses.len(),
        summary.join("; ")
    );
    Ok(())
}

fn replace_check(path: &Path, from: Option<u16>, to: Option<u16>) -> Result<(), String> {
    use rme_editor::{
        count_items, find_items, find_tiles_by_type, replace_items, History, ReplaceRule,
        SearchScope, TileSearchType, DEFAULT_SEARCH_LIMIT,
    };
    use std::collections::HashMap;

    let mut map = load_map_full(path)?;
    let original = map.clone();

    let (from, to) = match (from, to) {
        (Some(from), Some(to)) => (from, to),
        _ => {
            fn count(item: &rme_core::Item, counts: &mut HashMap<u16, usize>) {
                *counts.entry(item.id).or_default() += 1;
                for child in &item.children {
                    count(child, counts);
                }
            }
            let mut counts: HashMap<u16, usize> = HashMap::new();
            for tile in map.tiles.values() {
                if let Some(ground) = &tile.ground {
                    count(ground, &mut counts);
                }
                for item in &tile.items {
                    count(item, &mut counts);
                }
            }
            let from = counts
                .into_iter()
                .filter(|(id, _)| *id != 0 && *id != u16::MAX)
                .max_by_key(|(_, count)| *count)
                .map(|(id, _)| id)
                .ok_or("map has no items to replace")?;
            (from, from + 1)
        }
    };
    if from == 0 || to == 0 || from == to {
        return Err(format!("invalid replace rule {from} -> {to}"));
    }
    let rule = ReplaceRule { from, to };

    let found = find_items(&map, from, SearchScope::WholeMap, 0);
    let before_from = found.hits.len();
    let before_to = count_items(&map, to, SearchScope::WholeMap);
    let tile_counts: Vec<String> = TileSearchType::ALL
        .iter()
        .map(|tile_type| {
            format!(
                "{} {}",
                find_tiles_by_type(&map, *tile_type, SearchScope::WholeMap, 0)
                    .hits
                    .len(),
                tile_type.label()
            )
        })
        .collect();

    // Default-limit run on a copy: total caps at the limit.
    let mut capped_map = map.clone();
    let capped = replace_items(
        &mut capped_map,
        &[rule],
        SearchScope::WholeMap,
        DEFAULT_SEARCH_LIMIT,
        None,
    );
    let expected_capped = before_from.min(DEFAULT_SEARCH_LIMIT);
    if capped.totals != [expected_capped]
        || capped.truncated != [before_from > DEFAULT_SEARCH_LIMIT]
    {
        return Err(format!(
            "capped replace total {:?} (truncated {:?}), expected {expected_capped}",
            capped.totals, capped.truncated
        ));
    }

    // Unlimited run on the map itself, then roundtrip + undo/redo.
    let outcome = replace_items(&mut map, &[rule], SearchScope::WholeMap, 0, None);
    if outcome.totals != [before_from] {
        return Err(format!(
            "replace total {:?}, expected {before_from}",
            outcome.totals
        ));
    }
    let after_from = count_items(&map, from, SearchScope::WholeMap);
    let after_to = count_items(&map, to, SearchScope::WholeMap);
    if after_from != 0 || after_to != before_to + before_from {
        return Err(format!(
            "after replace: {after_from} x {from} (want 0), {after_to} x {to} (want {})",
            before_to + before_from
        ));
    }
    let mut reloaded = Map::load_bytes(&map.save_bytes())
        .map_err(|error| format!("replaced map does not reload: {error}"))?;
    // Houses/zones/spawns live in external XML, not in the OTBM
    // bytes; carry them over so only the map itself is compared.
    reloaded.houses = map.houses.clone();
    reloaded.zones = map.zones.clone();
    reloaded.monster_spawns = map.monster_spawns.clone();
    reloaded.npc_spawns = map.npc_spawns.clone();
    if !map.semantic_eq(&reloaded) {
        return Err("replaced map changed through save/load roundtrip".to_owned());
    }
    let mut history = History::new();
    for action in outcome.actions {
        history.push(action);
    }
    while history.can_undo() {
        history.undo(&mut map);
    }
    if !map.semantic_eq(&original) {
        return Err("undo did not restore the original map".to_owned());
    }
    while history.can_redo() {
        history.redo(&mut map);
    }
    if count_items(&map, to, SearchScope::WholeMap) != after_to {
        return Err("redo did not reapply the replace".to_owned());
    }

    println!(
        "replace-check {}: {} x {} -> {} ({} x {} before), capped at {}: {}, tile types: {}, roundtrip + undo/redo OK",
        path.display(),
        before_from,
        from,
        to,
        before_to,
        to,
        DEFAULT_SEARCH_LIMIT,
        expected_capped,
        tile_counts.join(", ")
    );
    Ok(())
}

/// Exercises the flag/zone/house/exit/waypoint/spawn brushes on a real
/// map (with its external XML): every paint is pushed to history and
/// undone, and the map must return to semantic equality with the
/// original. Nothing is written to disk.
fn special_check(path: &Path) -> Result<(), String> {
    use rme_core::TileFlags;
    use rme_editor::house_zone_spawn as special;
    use std::collections::HashSet;

    let mut map = load_map_full(path)?;
    let original = map.clone();
    let house_tiles = map
        .tiles
        .values()
        .filter(|tile| tile.house_id.is_some())
        .count();
    let zoned_tiles = map
        .tiles
        .values()
        .filter(|tile| !tile.zones.is_empty())
        .count();
    let monsters: usize = map
        .monster_spawns
        .iter()
        .map(|area| area.creatures.len())
        .sum();
    let npcs: usize = map.npc_spawns.iter().map(|area| area.creatures.len()).sum();
    println!(
        "special-check {}: {} houses ({} house tiles), {} zones ({} zoned tiles), {} waypoints, {} monster spawns ({} monsters), {} NPC spawns ({} NPCs)",
        path.display(),
        map.houses.len(),
        house_tiles,
        map.zones.len(),
        zoned_tiles,
        map.waypoints.len(),
        map.monster_spawns.len(),
        monsters,
        map.npc_spawns.len(),
        npcs
    );

    // A ground tile to paint on, preferring one outside any house.
    let spot = map
        .tiles
        .iter()
        .find(|(_, tile)| tile.ground.is_some() && tile.house_id.is_none())
        .map(|(position, _)| *position)
        .ok_or("no ground tile outside a house to paint on")?;
    let mut history = rme_editor::History::new();
    let blocking: HashSet<u16> = HashSet::new();

    history.push(special::paint_flag(&mut map, &[spot], TileFlags::NO_LOGOUT));
    if let Some(zone_id) = map.zones.first().map(|zone| zone.id) {
        history.push(special::paint_zone(&mut map, &[spot], zone_id));
    }
    if let Some(house) = map.houses.first() {
        let house_id = house.id;
        let options = special::HousePaintOptions::with_settings_defaults();
        history.push(special::paint_house(&mut map, &[spot], house_id, &options));
        history.push(special::undraw_house(&mut map, &[spot], &options));
        history.push(special::paint_house_exit(
            &mut map, house_id, spot, &blocking,
        ));
    }
    if let Some(waypoint) = map.waypoints.first() {
        let name = waypoint.name.clone();
        history.push(special::paint_waypoint(&mut map, &name, spot));
    }
    let monster_options = special::MonsterPaintOptions::default();
    history.push(special::paint_monster(
        &mut map,
        spot,
        "Rat",
        &monster_options,
    ));
    let npc_options = special::NpcPaintOptions::default();
    history.push(special::paint_npc(&mut map, spot, "Cipfried", &npc_options));
    history.push(special::undraw_npc(&mut map, spot));
    let spawn_options = special::SpawnMonsterOptions::default();
    let mut state = 0x2545_u32;
    let mut roll = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 16
    };
    let scatter_centre = spot.offset(10, 10, 0);
    if map
        .tiles
        .get(&scatter_centre)
        .is_some_and(|tile| tile.ground.is_some())
    {
        history.push(special::paint_spawn_monster(
            &mut map,
            scatter_centre,
            3,
            &["Rat".to_owned()],
            &spawn_options,
            &mut roll,
        ));
        history.push(special::undraw_spawn_monster(&mut map, scatter_centre));
    }
    history.push(special::paint_spawn_npc(&mut map, spot, 2));
    history.push(special::undraw_spawn_npc(&mut map, spot));

    let mut undone = 0;
    while history.undo(&mut map).is_some() {
        undone += 1;
    }
    if !map.semantic_eq(&original) {
        return Err("undoing the special-brush paints did not restore the map".to_owned());
    }
    println!("painted and undid {undone} actions at {spot}; map restored exactly");
    Ok(())
}

/// `ExportTilesetsWindow::OnClickOK` against real materials: export
/// the tilesets XML, reparse it as materials, and check every
/// exported brush/item resolves and tilesets come out name-sorted
/// with no raw-only Others. Without an item database every item id
/// is kept (the original, with client data loaded, drops unknown
/// ids); with one, the Others raw list is computed as the GUI does.
fn tilesets_export_check(
    materials: &Path,
    items: Option<&Path>,
    output: Option<&Path>,
) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(materials).map_err(|e| e.to_string())?;
    let mut item_database = rme_data::ItemDatabase::default();
    let mut others = Vec::new();
    if let Some(items) = items {
        let bytes =
            fs::read(items).map_err(|error| format!("cannot read {}: {error}", items.display()))?;
        let name = items
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if name == "items.otb" {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            item_database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let appearances = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            item_database = rme_data::ItemDatabase::from_appearances(&appearances);
        }
        item_database.apply_materials(&database);
        others = item_database.others_tileset();
        println!(
            "{}: {} item types, {} Others raw items",
            items.display(),
            item_database.len(),
            others.len()
        );
    }
    let has_items = items.is_some();
    let xml = database.export_tilesets_xml(
        &|id| {
            !has_items
                || u16::try_from(id)
                    .ok()
                    .is_some_and(|id| item_database.get(id).is_some())
        },
        &others,
    );
    if let Some(output) = output {
        fs::write(output, &xml)
            .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
        println!("wrote {}", output.display());
    }
    // Reparse the export as materials and verify its shape.
    let dir = std::env::temp_dir().join(format!("rme-tilesets-export-{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join("tilesets.xml");
    fs::write(&path, &xml).map_err(|error| error.to_string())?;
    let reparsed = rme_data::MaterialsDatabase::load(&path).map_err(|e| e.to_string())?;
    fs::remove_dir_all(&dir).ok();
    let names: Vec<&str> = reparsed
        .tilesets
        .iter()
        .map(|tileset| tileset.name.as_str())
        .collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    if names != sorted {
        return Err(format!("exported tilesets not name-sorted: {names:?}"));
    }
    let (mut brushes, mut items_count) = (0usize, 0usize);
    for tileset in &reparsed.tilesets {
        if tileset.name.eq_ignore_ascii_case("others")
            && tileset.terrain_entries.is_empty()
            && tileset.doodad_entries.is_empty()
            && tileset.item_entries.is_empty()
        {
            return Err("raw-only Others tileset was exported".to_owned());
        }
        for entry in tileset
            .terrain_entries
            .iter()
            .chain(&tileset.doodad_entries)
            .chain(&tileset.item_entries)
            .chain(&tileset.raw_entries)
        {
            match entry {
                rme_data::TilesetEntry::Brush(name) => {
                    brushes += 1;
                    if !database.brushes.iter().any(|brush| brush.name == *name) {
                        return Err(format!("exported unknown brush {name:?}"));
                    }
                }
                rme_data::TilesetEntry::Item(id) => {
                    items_count += 1;
                    if has_items && item_database.get(*id).is_none() {
                        return Err(format!("exported unknown item {id}"));
                    }
                }
            }
        }
    }
    println!(
        "materials: {} tilesets, {} brushes; exported {} tilesets, {brushes} brush entries, {items_count} item entries, {} bytes (reparse OK)",
        database.tilesets.len(),
        database.brushes.len(),
        reparsed.tilesets.len(),
        xml.len()
    );
    Ok(())
}

/// Tileset editor (`Materials::addToTileset`) over real materials:
/// unknown item changes nothing, a metaitem creates the tileset
/// without an entry, a normal item appends (duplicates too) and
/// gains has_raw/in_other_tileset, category-filtered tileset names
/// stay name-sorted, and the added entry shows in the export.
/// Without an item file, types are synthesised from the tileset
/// raw ranges so the check still runs on materials alone.
fn tileset_edit_check(materials: &Path, items: Option<&Path>) -> Result<(), String> {
    use rme_data::{AddToTilesetOutcome, TilesetCategoryType, TilesetEntry};
    let mut database = rme_data::MaterialsDatabase::load(materials).map_err(|e| e.to_string())?;
    let mut item_database;
    if let Some(items) = items {
        let bytes =
            fs::read(items).map_err(|error| format!("cannot read {}: {error}", items.display()))?;
        let name = items
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if name == "items.otb" {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            item_database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let appearances = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            item_database = rme_data::ItemDatabase::from_appearances(&appearances);
        }
    } else {
        let mut ids: Vec<u32> = database
            .tilesets
            .iter()
            .flat_map(|tileset| tileset.item_ranges.iter())
            .flat_map(|&(from, to)| from..=to.min(from + 64))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let mut appearances = rme_data::Appearances::default();
        appearances.objects = ids
            .into_iter()
            .map(|id| rme_data::Appearance {
                id,
                flags: Some(rme_data::appearances::AppearanceFlags::default()),
                ..rme_data::Appearance::default()
            })
            .collect();
        item_database = rme_data::ItemDatabase::from_appearances(&appearances);
    }
    item_database.apply_materials(&database);
    let tilesets_before = database.tilesets.len();
    // Unknown item: nothing created.
    let unknown = (1..=u16::MAX)
        .rev()
        .find(|id| item_database.get(*id).is_none())
        .ok_or("no unknown item id available")?;
    if database.add_to_tileset(
        &mut item_database,
        "rme-check-new",
        unknown,
        TilesetCategoryType::Raw,
    ) != AddToTilesetOutcome::UnknownItem
        || database.tilesets.len() != tilesets_before
    {
        return Err("unknown item changed the tilesets".to_owned());
    }
    // Metaitem (when materials declare one): tileset, no entry.
    let mut meta_note = "no metaitems".to_owned();
    if let Some(&meta_id) = database.metaitem_ids.first() {
        let meta_id = u16::try_from(meta_id).map_err(|_| "metaitem id out of range")?;
        match database.add_to_tileset(
            &mut item_database,
            "rme-check-new",
            meta_id,
            TilesetCategoryType::Terrain,
        ) {
            AddToTilesetOutcome::MetaItem { created_tileset } => {
                let tileset = database
                    .tilesets
                    .iter()
                    .find(|tileset| tileset.name == "rme-check-new")
                    .ok_or("metaitem tileset missing")?;
                if !tileset.terrain_entries.is_empty() {
                    return Err("metaitem gained a tileset entry".to_owned());
                }
                meta_note = format!("metaitem {meta_id} created={created_tileset} no entry");
            }
            other => return Err(format!("metaitem outcome {other:?}")),
        }
    }
    // Normal item: append twice, flags set, export carries it.
    let normal = item_database
        .iter()
        .find(|item| !item.is_metaitem)
        .map(|item| item.id)
        .ok_or("no normal item type available")?;
    for _ in 0..2 {
        match database.add_to_tileset(
            &mut item_database,
            "rme-check-new",
            normal,
            TilesetCategoryType::Terrain,
        ) {
            AddToTilesetOutcome::Added { .. } => {}
            other => return Err(format!("normal item outcome {other:?}")),
        }
    }
    let item = item_database.get(normal).ok_or("normal item vanished")?;
    if !item.has_raw || !item.in_other_tileset {
        return Err("normal item flags not set".to_owned());
    }
    let tileset = database
        .tilesets
        .iter()
        .find(|tileset| tileset.name == "rme-check-new")
        .ok_or("new tileset missing")?;
    if tileset.terrain_entries != [TilesetEntry::Item(normal), TilesetEntry::Item(normal)] {
        return Err(format!("new tileset entries {:?}", tileset.terrain_entries));
    }
    let names = database.tileset_names(None);
    let mut sorted = names.clone();
    sorted.sort();
    if names != sorted || !names.iter().any(|name| name == "rme-check-new") {
        return Err("tileset names not sorted/complete".to_owned());
    }
    let terrain_names = database.tileset_names(Some(TilesetCategoryType::Terrain));
    if !terrain_names.iter().any(|name| name == "rme-check-new") {
        return Err("terrain-filtered names miss the new tileset".to_owned());
    }
    database.modify(true);
    let xml = database.export_tilesets_xml(&|_| true, &[]);
    if !xml.contains("<tileset name=\"rme-check-new\">")
        || !xml.contains(&format!("<item id=\"{normal}\"/>"))
    {
        return Err("export misses the added tileset entry".to_owned());
    }
    println!(
        "tileset-edit-check {}: {} tilesets, {} item types, unknown {unknown} inert, {meta_note}, item {normal} appended twice with flags, {} terrain tilesets, export carries it",
        materials.display(),
        database.tilesets.len(),
        item_database.len(),
        terrain_names.len()
    );
    Ok(())
}

/// Edit → Jump to Brush / Jump to Item over real materials (and,
/// when given, a real item database): the prompt/no-matches
/// placeholders, non-raw hits in multimap name order before raw
/// hits in id order, the OK immediate-search fallback, and the
/// five Jump to Item modes incl. Tile Types selecting nothing.
fn jump_check(materials: &Path, items: Option<&Path>) -> Result<(), String> {
    use rme_editor::{
        builtin_jump_brushes, jump_brush_ok_result, search_jump_brushes, JumpBrushEntry,
        JumpBrushKind, JumpBrushResults, JumpBrushTarget, JumpItemMode, JumpItemSearch,
    };
    let database = rme_data::MaterialsDatabase::load(materials).map_err(|e| e.to_string())?;
    let mut entries = builtin_jump_brushes();
    let mut skipped = 0;
    for brush in &database.brushes {
        let kind = if brush.is_ground() {
            JumpBrushKind::Ground
        } else if brush.is_wall() {
            JumpBrushKind::Wall
        } else if brush.is_carpet() {
            JumpBrushKind::Carpet
        } else if brush.is_table() {
            JumpBrushKind::Table
        } else if brush.is_doodad() {
            JumpBrushKind::Doodad
        } else {
            skipped += 1;
            continue;
        };
        entries.push(JumpBrushEntry::new(
            brush.name.clone(),
            JumpBrushTarget::Materials {
                kind,
                name: brush.name.clone(),
            },
        ));
    }
    let mut item_database = rme_data::ItemDatabase::default();
    if let Some(items) = items {
        let bytes =
            fs::read(items).map_err(|error| format!("cannot read {}: {error}", items.display()))?;
        let name = items
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if name == "items.otb" {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            item_database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let appearances = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            item_database = rme_data::ItemDatabase::from_appearances(&appearances);
        }
        item_database.apply_materials(&database);
        item_database.others_tileset();
    }
    if search_jump_brushes(&entries, &item_database, "g") != JumpBrushResults::Prompt {
        return Err("one-character query did not yield the prompt placeholder".to_owned());
    }
    if search_jump_brushes(&entries, &item_database, "zzqqxx") != JumpBrushResults::NoMatches {
        return Err("nonsense query did not yield the no-matches placeholder".to_owned());
    }
    let mut summary = Vec::new();
    for query in ["grass", "wall", "brush", "door"] {
        let results = search_jump_brushes(&entries, &item_database, query);
        let hits = results.entries();
        if hits.is_empty() {
            return Err(format!("query {query:?} found nothing"));
        }
        let needle = query.to_ascii_lowercase();
        let mut raw_ids = Vec::new();
        let mut previous_name: Option<&str> = None;
        for hit in hits {
            if !hit.name.to_ascii_lowercase().contains(&needle) {
                return Err(format!("hit {:?} does not contain {query:?}", hit.name));
            }
            match &hit.target {
                JumpBrushTarget::Raw(id) => raw_ids.push(*id),
                _ => {
                    if !raw_ids.is_empty() {
                        return Err(format!("non-raw hit {:?} after raw hits", hit.name));
                    }
                    if let Some(previous) = previous_name {
                        if previous > hit.name.as_str() {
                            return Err(format!(
                                "non-raw hits out of multimap order: {previous:?} before {:?}",
                                hit.name
                            ));
                        }
                    }
                    previous_name = Some(&hit.name);
                }
            }
        }
        if !raw_ids.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(format!("raw hits for {query:?} not in id order"));
        }
        // OK while the placeholder shows searches immediately and
        // picks the first hit.
        let ok = jump_brush_ok_result(
            &JumpBrushResults::Prompt,
            None,
            &entries,
            &item_database,
            query,
        );
        if ok.as_ref() != hits.first() {
            return Err(format!("OK fallback for {query:?} is not the first hit"));
        }
        summary.push(format!(
            "{query}: {} hits ({} raw)",
            hits.len(),
            raw_ids.len()
        ));
    }
    // Jump to Item modes over the same database.
    let mut modes = Vec::new();
    for mode in JumpItemMode::ALL {
        let mut search = JumpItemSearch::new(mode);
        if mode == JumpItemMode::Names {
            search.name = "grass".to_owned();
        }
        let results = search.result_ids(&item_database);
        if mode == JumpItemMode::TileTypes && (!results.is_empty() || !search.ok_enabled(false)) {
            return Err("Tile Types mode must list nothing yet enable OK".to_owned());
        }
        modes.push(format!("{}: {}", mode.label(), results.len()));
    }
    println!(
        "jump-check {}: {} non-raw brushes ({} materials, {} built-in, {} skipped kinds), {} item types; {}; modes [{}]",
        materials.display(),
        entries.len(),
        database.brushes.len(),
        builtin_jump_brushes().len(),
        skipped,
        item_database.len(),
        summary.join(", "),
        modes.join(", ")
    );
    Ok(())
}

/// `IOMinimap::saveMinimap`: OTMM blocks or tiled PNG/BMP images.
/// Without a client data file every colour is 0 (the original needs the
/// item database loaded for colours, blocking and ground speed).
fn minimap_export(args: &[String]) -> Result<(), String> {
    use rme_data::{MinimapBlocks, MinimapDatabase, MinimapExportMode};
    let [map_path, out_dir, rest @ ..] = args else {
        return Err(
            "usage: rme-cli minimap-export <map.otbm> <out-dir> [otmm|png|bmp] [all|ground|floor:N] [appearances.dat|items.otb]"
                .to_owned(),
        );
    };
    let mut format = "otmm";
    let mut mode = MinimapExportMode::AllFloors;
    let mut database = MinimapDatabase::new();
    for arg in rest {
        match arg.as_str() {
            "otmm" | "png" | "bmp" => format = arg,
            "all" => mode = MinimapExportMode::AllFloors,
            "ground" => mode = MinimapExportMode::GroundFloor,
            _ if arg.starts_with("floor:") => {
                let floor = arg[6..]
                    .parse()
                    .map_err(|_| format!("bad floor in {arg}"))?;
                mode = MinimapExportMode::SpecificFloor(floor);
            }
            _ => {
                let path = Path::new(arg);
                let bytes = fs::read(path)
                    .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
                if arg.ends_with(".otb") {
                    let otb =
                        rme_data::OtbDatabase::parse(&bytes).map_err(|error| error.to_string())?;
                    database.overlay_otb(&otb);
                } else {
                    let appearances =
                        rme_data::Appearances::parse(&bytes).map_err(|error| error.to_string())?;
                    database.overlay_appearances(&appearances);
                }
            }
        }
    }
    let map = load_map(Path::new(map_path))?;
    let out_dir = Path::new(out_dir);
    fs::create_dir_all(out_dir)
        .map_err(|error| format!("cannot create {}: {error}", out_dir.display()))?;
    let stem = Path::new(map_path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "minimap".to_owned());
    println!(
        "map: {} tiles, {} item types with minimap data",
        map.tiles.len(),
        database.len()
    );
    if format == "otmm" {
        let blocks = MinimapBlocks::build(&map, &database, mode, None);
        let bytes = blocks.to_otmm();
        // Verify our own export parses back to the same blocks.
        let parsed = MinimapBlocks::parse_otmm(&bytes).map_err(|error| error.to_string())?;
        if parsed != blocks {
            return Err("OTMM roundtrip mismatch".to_owned());
        }
        let path = out_dir.join(format!("{stem}.otmm"));
        fs::write(&path, &bytes)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        println!(
            "{}: {} blocks, {} seen tiles, {} bytes (roundtrip OK)",
            path.display(),
            blocks.block_count(),
            blocks.seen_tiles(),
            bytes.len()
        );
    } else {
        let images =
            rme_data::export_minimap_images(&map, &database, mode, 1024, None, &stem, format)
                .map_err(|error| error.to_string())?;
        for image in &images {
            let bytes = if format == "png" {
                image.to_png()
            } else {
                image.to_bmp()
            };
            let path = out_dir.join(&image.name);
            fs::write(&path, &bytes)
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            println!(
                "{}: {}x{}, {} bytes",
                path.display(),
                image.width,
                image.height,
                bytes.len()
            );
        }
        println!("{} images", images.len());
    }
    Ok(())
}

/// Creature databases against a real map: names the map spawns start
/// as missing types (as during `IOMapOTBM` load), then the datapack
/// directories — given, or found from the map path like
/// `findCreatureDirectories` — fill them in.
/// Simulate every animated object/outfit in an `appearances.dat`
/// through the ported `Animator`: frames must stay in range and the
/// sprite chosen for a frame must come from the appearance's sprite
/// list. Also reports how the animation fields are used in the file
/// (synchronized/async, random start, loop types, duration ranges).
/// Palette icon look ids: every brush's `getLookID` resolved against
/// an optional item database (appearances.dat / items.otb), with the
/// per-kind precedence of the original brush loaders. With an
/// appearances file, also counts how many resolved look ids name an
/// object appearance with a first sprite (what the GUI icon draws).
fn icon_check(materials: &Path, items: Option<&Path>) -> Result<(), String> {
    let database = rme_data::MaterialsDatabase::load(materials).map_err(|e| e.to_string())?;
    let mut item_database = rme_data::ItemDatabase::default();
    let mut appearances = None;
    if let Some(items) = items {
        let bytes =
            fs::read(items).map_err(|error| format!("cannot read {}: {error}", items.display()))?;
        let name = items
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if name == "items.otb" {
            let otb = rme_data::OtbDatabase::parse(&bytes).map_err(|e| e.to_string())?;
            item_database = rme_data::ItemDatabase::from_otb(&otb);
        } else {
            let parsed = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
            item_database = rme_data::ItemDatabase::from_appearances(&parsed);
            appearances = Some(parsed);
        }
        println!(
            "{}: {} item types for server_lookid resolution",
            items.display(),
            item_database.len()
        );
    }
    type KindMatch = fn(&rme_data::BrushDef) -> bool;
    let kinds: [(&str, KindMatch); 5] = [
        ("ground", |brush| brush.is_ground()),
        ("wall", |brush| brush.is_wall()),
        ("carpet", |brush| brush.is_carpet()),
        ("table", |brush| brush.is_table()),
        ("doodad", |brush| brush.is_doodad()),
    ];
    let mut total = 0usize;
    let mut with_icon = 0usize;
    let mut with_sprite = 0usize;
    for (label, matches) in kinds {
        let brushes: Vec<&rme_data::BrushDef> = database
            .brushes
            .iter()
            .filter(|brush| matches(brush))
            .collect();
        let lookid = brushes
            .iter()
            .filter(|brush| brush.look_id.is_some())
            .count();
        let server = brushes
            .iter()
            .filter(|brush| brush.server_look_id.is_some())
            .count();
        let resolved: Vec<u32> = brushes
            .iter()
            .filter_map(|brush| item_database.brush_look_id(brush))
            .collect();
        let sprites = appearances.as_ref().map(|appearances| {
            resolved
                .iter()
                .filter(|look_id| {
                    appearances
                        .object(**look_id)
                        .is_some_and(|appearance| appearance.first_sprite_id().is_some())
                })
                .count()
        });
        total += brushes.len();
        with_icon += resolved.len();
        with_sprite += sprites.unwrap_or(0);
        match sprites {
            Some(sprites) => println!(
                "{label}: {} brushes, {lookid} lookid, {server} server_lookid, \
                 {} resolved icons, {sprites} with a sprite",
                brushes.len(),
                resolved.len()
            ),
            None => println!(
                "{label}: {} brushes, {lookid} lookid, {server} server_lookid, \
                 {} resolved icons",
                brushes.len(),
                resolved.len()
            ),
        }
    }
    println!(
        "icon-check {}: {total} brushes, {with_icon} with a resolved icon look id{}",
        materials.display(),
        if appearances.is_some() {
            format!(", {with_sprite} naming an appearance sprite")
        } else {
            String::new()
        }
    );
    Ok(())
}

/// `outfit-check <appearances.dat>`: creature look statistics plus a
/// self-test of the outfit sprite selection and template
/// colourisation (`BlitCreature` + `OutfitImage::getRGBAData`).
/// Every outfit is resolved for all four directions and every addon
/// combination its rows allow; indices must stay inside the sprite
/// count the original allocates.
fn outfit_check(path: &Path) -> Result<(), String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let appearances = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
    let mut with_info = 0usize;
    let mut two_layers = 0usize;
    let mut with_addons = 0usize;
    let mut south_sprite = 0usize;
    let mut resolved = 0usize;
    for outfit in &appearances.outfits {
        let Some(info) = outfit.outfit_sprite_info() else {
            continue;
        };
        with_info += 1;
        two_layers += usize::from(info.layers >= 2);
        with_addons += usize::from(info.pattern_height > 1);
        let count = outfit.outfit_sprite_count();
        if outfit
            .outfit_sprites(rme_data::DIRECTION_SOUTH, 0)
            .first()
            .is_some_and(|sprite| sprite.sprite_id != 0)
        {
            south_sprite += 1;
        }
        let addon_rows = info.pattern_height.saturating_sub(1).min(8);
        for direction in 0..4 {
            for addon in 0..(1i32 << addon_rows) {
                for sprite in outfit.outfit_sprites(direction, addon) {
                    if sprite.index >= count {
                        return Err(format!(
                            "outfit {}: sprite index {} outside count {count}",
                            outfit.id, sprite.index
                        ));
                    }
                    resolved += 1;
                }
            }
        }
    }
    // Colourisation self-test on synthetic pixels: template yellow
    // (head) with colour 94 (pure red) tints grey to red-only, an
    // unmarked pixel stays, and an addon pixel composites over.
    let base = rme_data::SpriteImage {
        width: 2,
        height: 1,
        pixels: vec![0xBF, 0xBF, 0xBF, 255, 0xBF, 0xBF, 0xBF, 255],
    };
    let template = rme_data::SpriteImage {
        width: 2,
        height: 1,
        pixels: vec![0, 255, 255, 255, 255, 0, 255, 0],
    };
    let outfit = rme_data::Outfit {
        look_head: 94,
        ..rme_data::Outfit::default()
    };
    let mut colored = rme_data::colorize_outfit_sprite(&base, Some(&template), &outfit);
    if colored.pixels[0..4] != [0, 0, 0xBF, 255] || colored.pixels[4..8] != [0xBF, 0xBF, 0xBF, 255]
    {
        return Err("outfit colourisation self-test failed".to_owned());
    }
    let addon = rme_data::SpriteImage {
        width: 2,
        height: 1,
        pixels: vec![255, 0, 255, 0, 10, 20, 30, 255],
    };
    rme_data::composite_over(&mut colored, &addon);
    if colored.pixels[0..4] != [0, 0, 0xBF, 255] || colored.pixels[4..8] != [10, 20, 30, 255] {
        return Err("outfit addon composite self-test failed".to_owned());
    }
    println!(
        "outfit-check {}: {} outfits ({with_info} with sprite info, {two_layers} two-layer, \
         {with_addons} with addon rows, {south_sprite} with a south sprite), \
         {resolved} direction/addon sprites resolved, fallback look {} {}, \
         colourise+composite self-test OK",
        path.display(),
        appearances.outfits.len(),
        rme_data::FALLBACK_LOOK_TYPE,
        if appearances
            .outfit(rme_data::FALLBACK_LOOK_TYPE as u32)
            .is_some()
        {
            "present"
        } else {
            "absent"
        },
    );
    Ok(())
}

fn animation_check(path: &Path) -> Result<(), String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let appearances = rme_data::Appearances::parse(&bytes).map_err(|e| e.to_string())?;
    let groups: [(&str, &[rme_data::appearances::Appearance]); 4] = [
        ("objects", &appearances.objects),
        ("outfits", &appearances.outfits),
        ("effects", &appearances.effects),
        ("missiles", &appearances.missiles),
    ];
    let mut animated = 0usize;
    let mut synchronized = 0usize;
    let mut random_start = 0usize;
    let mut pingpong = 0usize;
    let mut counted = 0usize;
    let mut ranged_durations = 0usize;
    let mut zero_durations = 0usize;
    let mut max_phases = 0usize;
    let mut completed = 0usize;
    let mut not_all_phases_visited = 0usize;
    for (label, appearances) in groups {
        let mut label_animated = 0usize;
        for appearance in appearances {
            let Some(info) = appearance.sprite_info() else {
                continue;
            };
            let Some(animation) = &info.animation else {
                continue;
            };
            if animation.phases.is_empty() {
                continue;
            }
            animated += 1;
            label_animated += 1;
            synchronized += usize::from(animation.synchronized);
            random_start += usize::from(animation.random_start_phase);
            pingpong += usize::from(animation.loop_type < 0);
            counted += usize::from(animation.loop_type > 0);
            ranged_durations += animation
                .phases
                .iter()
                .filter(|phase| phase.duration_min != phase.duration_max)
                .count();
            zero_durations += animation
                .phases
                .iter()
                .filter(|phase| phase.duration_max == 0)
                .count();
            max_phases = max_phases.max(animation.phases.len());
            // Only objects and outfits get an Animator in the
            // original; effects/missiles are counted, not simulated.
            if label != "objects" && label != "outfits" {
                continue;
            }
            let seed = u64::from(appearance.id).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut animator = rme_data::Animator::from_animation(animation, seed, 1000)
                .ok_or("animated appearance without phases")?;
            // Three full cycles (plus a margin for counted loops),
            // sampled finer than any sane phase duration.
            let span = animator.total_duration().max(1) * 3 + 1000;
            let mut visited = vec![false; animation.phases.len()];
            let mut now = 1000i64;
            while now <= 1000 + span {
                let frame = animator.get_frame(now);
                if frame >= animation.phases.len() {
                    return Err(format!(
                        "{label} {}: frame {frame} out of range ({} phases)",
                        appearance.id,
                        animation.phases.len()
                    ));
                }
                visited[frame] = true;
                if let Some(sprite_id) = appearance.sprite_id_for_frame(0, 0, 7, None, None, frame)
                {
                    if !info.sprite_ids.contains(&sprite_id) {
                        return Err(format!(
                            "{label} {}: frame {frame} sprite {sprite_id} not in sprite list",
                            appearance.id
                        ));
                    }
                }
                now += 37;
            }
            completed += usize::from(animator.is_complete());
            not_all_phases_visited += usize::from(visited.iter().any(|seen| !seen));
        }
        println!(
            "{label}: {} appearances, {label_animated} animated",
            appearances.len()
        );
    }
    println!(
        "{animated} animated (max {max_phases} phases): {synchronized} synchronized, \
         {} async, {random_start} random start, {pingpong} ping-pong, {counted} counted, \
         {ranged_durations} ranged durations, {zero_durations} zero durations",
        animated - synchronized
    );
    println!(
        "simulation OK: {completed} counted animations completed, \
         {not_all_phases_visited} did not visit every phase in three cycles"
    );
    Ok(())
}

fn creature_check(
    path: &Path,
    monsters_dir: Option<&Path>,
    npcs_dir: Option<&Path>,
) -> Result<(), String> {
    use rme_data::{find_creature_directories, CreatureDatabase, CreatureKind};

    let map = load_map_full(path)?;
    let mut monsters = CreatureDatabase::new(CreatureKind::Monster);
    let mut npcs = CreatureDatabase::new(CreatureKind::Npc);
    for area in &map.monster_spawns {
        for creature in &area.creatures {
            monsters.add_missing(&creature.name);
        }
    }
    for area in &map.npc_spawns {
        for creature in &area.creatures {
            npcs.add_missing(&creature.name);
        }
    }
    let spawned = (monsters.len(), npcs.len());

    let found = find_creature_directories(path);
    let monsters_dir = monsters_dir.map(Path::to_path_buf).or(found.monsters);
    let npcs_dir = npcs_dir.map(Path::to_path_buf).or(found.npcs);
    if let Some(dir) = &monsters_dir {
        monsters
            .load_from_directory(dir)
            .map_err(|error| error.to_string())?;
    }
    if let Some(dir) = &npcs_dir {
        npcs.load_from_directory(dir)
            .map_err(|error| error.to_string())?;
    }

    for (label, database, dir, spawned) in [
        ("monsters", &monsters, &monsters_dir, spawned.0),
        ("npcs", &npcs, &npcs_dir, spawned.1),
    ] {
        let missing = database.missing_names();
        let with_look = database
            .iter()
            .filter(|creature| creature.outfit.look_type != 0 || creature.outfit.look_item != 0)
            .count();
        println!(
            "creature-check {label}: {} types ({} with a look), {} spawned names, {} missing, {} warnings, dir {}",
            database.len(),
            with_look,
            spawned,
            missing.len(),
            database.warnings.len(),
            dir.as_ref().map_or("none".to_owned(), |dir| dir.display().to_string())
        );
        if !missing.is_empty() {
            let shown: Vec<&str> = missing.iter().take(10).map(String::as_str).collect();
            println!(
                "  missing: {}{}",
                shown.join(", "),
                if missing.len() > 10 { ", …" } else { "" }
            );
        }
        // The editor's own cache format must at least re-parse.
        let xml = database.save_to_xml();
        let root = rme_data::parse_xml(xml.as_bytes())
            .map_err(|error| format!("saved {label} XML does not re-parse: {error}"))?;
        println!(
            "  saveToXML: {} bytes, {} entries",
            xml.len(),
            root.children.len()
        );
    }
    Ok(())
}

/// Lua headless: discover scripts in a directory (metadata from
/// header comments / manifest.lua), run the enabled autorun ones
/// in the sandboxed engine and print everything they print.
fn lua_check(scripts_dir: &Path) -> Result<(), String> {
    let mut manager = rme_lua::ScriptManager::new();
    if !manager.initialize(scripts_dir) {
        return Err(manager.last_error().to_owned());
    }
    for script in manager.scripts() {
        println!(
            "{} | {} | {} | {}{}",
            script.display_name(),
            script.file_name(),
            script.author(),
            script.version(),
            if script.should_auto_run() {
                " | autorun"
            } else {
                ""
            }
        );
    }
    for line in manager.take_print_output() {
        println!("[Lua] {line}");
    }
    if let Some(dialog) = manager.pending_dialog() {
        println!(
            "[Lua] script waiting for dialog '{}' (headless: not shown)",
            dialog.borrow().title
        );
    }
    println!("{} scripts discovered", manager.scripts().len());
    Ok(())
}

/// Run one Lua script file in the sandboxed engine with the
/// standalone APIs (Position/Color) registered.
fn lua_run(script: &Path) -> Result<(), String> {
    for line in rme_lua::run_script_file(script)? {
        println!("{line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::{Position, SpawnArea, SpawnedCreature};

    #[test]
    fn convert_otbm_otgz_roundtrip() {
        let dir = std::env::temp_dir().join(format!("rme-cli-otgz-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = Map {
            house_file: Some(b"map-house.xml".to_vec()),
            spawn_monster_file: Some(b"map-monster.xml".to_vec()),
            spawn_npc_file: Some(b"map-npc.xml".to_vec()),
            ..Map::default()
        };
        let tile = rme_core::Tile {
            ground: Some(rme_core::Item::new(4526)),
            house_id: Some(1),
            ..rme_core::Tile::default()
        };
        map.tiles.insert(Position::new(100, 100, 7), tile);
        map.houses.push(rme_core::House {
            id: 1,
            name: "Villa".into(),
            exit: Position::new(99, 100, 7),
            town_id: 1,
            ..rme_core::House::default()
        });
        map.monster_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 2,
            creatures: vec![SpawnedCreature {
                name: "Rat".into(),
                z: 7,
                spawn_time: 60,
                weight: Some(100),
                ..SpawnedCreature::default()
            }],
            ..Default::default()
        });
        let otbm_path = dir.join("map.otbm");
        fs::write(&otbm_path, map.save_bytes()).unwrap();
        rme_data::external::save_external_files(&map, &dir).unwrap();

        let otgz_path = dir.join("map.otgz");
        convert(&otbm_path, &otgz_path).unwrap();
        verify(&otgz_path).unwrap();
        inspect(&otgz_path).unwrap();
        semantic_verify(&otgz_path).unwrap();

        let back_path = dir.join("back.otbm");
        convert(&otgz_path, &back_path).unwrap();
        let reloaded = load_map_full(&back_path).unwrap();
        // The missing zones file gets its `<stem>-zones.xml`
        // default name on load, as in the original.
        let mut expected = map.clone();
        expected.zone_file = Some(b"map-zones.xml".to_vec());
        assert!(expected.semantic_eq(&reloaded), "{reloaded:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn convert_otbm_otmm_roundtrip() {
        let dir = std::env::temp_dir().join(format!("rme-cli-otmm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = Map {
            descriptions: vec![b"legacy".to_vec()],
            ..Map::default()
        };
        let tile = rme_core::Tile {
            house_id: Some(1),
            ground: Some(rme_core::Item::new(4526)),
            ..rme_core::Tile::default()
        };
        map.tiles.insert(Position::new(100, 100, 7), tile);
        map.houses.push(rme_core::House {
            id: 1,
            name: "Villa".into(),
            exit: Position::new(99, 100, 7),
            rent: 500,
            town_id: 1,
            beds: 2,
            ..rme_core::House::default()
        });
        map.towns.push(rme_core::Town {
            id: 1,
            name: b"Thais".to_vec(),
            temple: Position::new(100, 101, 7),
            unknown_tail: Vec::new(),
        });
        map.monster_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 2,
            creatures: vec![SpawnedCreature {
                name: "Rat".into(),
                z: 7,
                spawn_time: 60,
                weight: Some(100),
                ..SpawnedCreature::default()
            }],
            ..Default::default()
        });
        let otbm_path = dir.join("map.otbm");
        fs::write(&otbm_path, map.save_bytes()).unwrap();
        // Houses/spawns live in external XML next to the OTBM; give the
        // map filenames so the first conversion sees them.
        let mut with_files = map.clone();
        with_files.house_file = Some(b"map-house.xml".to_vec());
        with_files.spawn_monster_file = Some(b"map-monster.xml".to_vec());
        fs::write(&otbm_path, with_files.save_bytes()).unwrap();
        rme_data::external::save_external_files(&with_files, &dir).unwrap();

        let otmm_path = dir.join("map.otmm");
        convert(&otbm_path, &otmm_path).unwrap();
        let loaded = load_map_full(&otmm_path).unwrap();
        assert_eq!(loaded.houses.len(), 1);
        assert_eq!(loaded.monster_spawns.len(), 1);
        assert_eq!(loaded.towns.len(), 1);

        let back_path = dir.join("back.otbm");
        convert(&otmm_path, &back_path).unwrap();
        let reloaded = load_map_full(&back_path).unwrap();
        assert_eq!(reloaded.houses[0].name, "Villa");
        assert_eq!(reloaded.monster_spawns[0].creatures[0].name, "Rat");
        assert!(dir.join("back-house.xml").is_file());
        assert!(dir.join("back-monster.xml").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn settings_check_roundtrips_a_config_file() {
        let dir = std::env::temp_dir().join(format!("rme-cli-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rme.cfg");
        std::fs::write(
            &path,
            "file1=/maps/canary.otbm\n[Editor]\nUNDO_SIZE=25\n[Window]\nWELCOME_DIALOG=0\n",
        )
        .unwrap();
        settings_check(Some(&path)).unwrap();
        settings_check(None).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn history_check_walks_rows_on_saved_map() {
        let dir = std::env::temp_dir().join(format!("rme-cli-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = Map::default();
        for x in 100..103 {
            map.tiles.insert(
                Position::new(x, 100, 7),
                rme_core::Tile {
                    ground: Some(rme_core::Item::new(4526)),
                    ..rme_core::Tile::default()
                },
            );
        }
        let path = dir.join("map.otbm");
        fs::write(&path, map.save_bytes()).unwrap();
        history_check(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn border_ops_check_runs_on_saved_map_and_materials() {
        let dir = std::env::temp_dir().join(format!("rme-cli-border-ops-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let materials = dir.join("materials.xml");
        std::fs::write(
            &materials,
            "<materials>\
             <brush name=\"grass\" type=\"ground\">\
             <item id=\"4526\" chance=\"10\"/><item id=\"4515\" chance=\"10\"/></brush>\
             <brush name=\"earth\" type=\"ground\"><item id=\"103\" chance=\"1\"/></brush>\
             </materials>",
        )
        .unwrap();
        let mut map = Map::default();
        for x in 100..103 {
            for y in 100..103 {
                map.tiles.insert(
                    Position::new(x, y, 7),
                    rme_core::Tile {
                        ground: Some(rme_core::Item::new(if x == 101 && y == 101 {
                            4526
                        } else {
                            103
                        })),
                        ..rme_core::Tile::default()
                    },
                );
            }
        }
        let path = dir.join("map.otbm");
        fs::write(&path, map.save_bytes()).unwrap();
        border_ops_check(&materials, &path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copybuffer_check_runs_on_saved_map_and_materials() {
        let dir = std::env::temp_dir().join(format!("rme-cli-copybuffer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let materials = dir.join("materials.xml");
        std::fs::write(
            &materials,
            "<materials>\
             <brush name=\"grass\" type=\"ground\">\
             <item id=\"4526\" chance=\"10\"/></brush>\
             <brush name=\"earth\" type=\"ground\"><item id=\"103\" chance=\"1\"/></brush>\
             </materials>",
        )
        .unwrap();
        let mut map = Map::default();
        for x in 100..108 {
            for y in 100..108 {
                map.tiles.insert(
                    Position::new(x, y, 7),
                    rme_core::Tile {
                        ground: Some(rme_core::Item::new(if x < 104 { 4526 } else { 103 })),
                        ..rme_core::Tile::default()
                    },
                );
            }
        }
        let path = dir.join("map.otbm");
        fs::write(&path, map.save_bytes()).unwrap();
        copybuffer_check(&materials, &path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn search_check_runs_on_saved_map() {
        let dir = std::env::temp_dir().join(format!("rme-cli-search-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = Map::default();
        let tile = map.tile_mut(Position::new(100, 100, 7));
        tile.ground = Some(rme_core::Item::new(4526));
        tile.items = vec![
            rme_core::Item {
                id: 200,
                attributes: vec![rme_core::ItemAttribute::UniqueId(9)],
                ..rme_core::Item::default()
            },
            rme_core::Item::new(201),
            rme_core::Item::new(201),
        ];
        let path = dir.join("map.otbm");
        fs::write(&path, map.save_bytes()).unwrap();
        search_check(&path, None, None).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn map_check_runs_on_saved_map() {
        let dir = std::env::temp_dir().join(format!("rme-cli-map-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = Map {
            descriptions: vec![b"test".to_vec()],
            towns: vec![rme_core::Town {
                id: 1,
                name: b"Thais".to_vec(),
                temple: Position::new(100, 100, 7),
                unknown_tail: vec![],
            }],
            houses: vec![rme_core::House {
                id: 1,
                name: "House".to_owned(),
                town_id: 1,
                ..rme_core::House::default()
            }],
            ..Map::default()
        };
        let tile = map.tile_mut(Position::new(100, 100, 7));
        tile.ground = Some(rme_core::Item::new(4526));
        tile.house_id = Some(1);
        let path = dir.join("map.otbm");
        fs::write(&path, map.save_bytes()).unwrap();
        map_check(&path, None).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_check_runs_on_saved_map() {
        let dir = std::env::temp_dir().join(format!("rme-cli-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = Map {
            towns: vec![rme_core::Town {
                id: 1,
                name: b"Thais".to_vec(),
                temple: Position::new(100, 100, 7),
                unknown_tail: vec![],
            }],
            houses: vec![rme_core::House {
                id: 1,
                name: "House".to_owned(),
                exit: Position::new(101, 100, 7),
                town_id: 1,
                ..rme_core::House::default()
            }],
            ..Map::default()
        };
        let tile = map.tile_mut(Position::new(100, 100, 7));
        tile.ground = Some(rme_core::Item::new(4526));
        tile.house_id = Some(1);
        let path = dir.join("map.otbm");
        fs::write(&path, map.save_bytes()).unwrap();
        import_check(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_check_runs_on_saved_map_and_materials() {
        let dir = std::env::temp_dir().join(format!("rme-cli-cleanup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let materials = dir.join("materials.xml");
        std::fs::write(
            &materials,
            "<materials>\
             <tileset name=\"Corpses\"><doodad_and_raw>\
             <item fromid=\"269\" toid=\"275\"/></doodad_and_raw></tileset>\
             </materials>",
        )
        .unwrap();
        let mut map = Map::default();
        let tile = map.tile_mut(Position::new(100, 100, 7));
        tile.ground = Some(rme_core::Item::new(4526));
        tile.items = vec![
            rme_core::Item::new(270),
            rme_core::Item::new(201),
            rme_core::Item::new(201),
        ];
        // Empty tile far from anything reachable.
        map.tile_mut(Position::new(500, 500, 7));
        map.monster_spawns = vec![
            rme_core::SpawnArea {
                center: Position::new(100, 100, 7),
                radius: 2,
                creatures: vec![rme_core::SpawnedCreature {
                    name: "Rat".to_owned(),
                    spawn_time: 60,
                    ..rme_core::SpawnedCreature::default()
                }],
                ..Default::default()
            },
            rme_core::SpawnArea {
                center: Position::new(300, 300, 7),
                radius: 2,
                creatures: Vec::new(),
                ..Default::default()
            },
        ];
        let path = dir.join("map.otbm");
        fs::write(&path, map.save_bytes()).unwrap();
        cleanup_check(&path, Some(&materials), None).unwrap();
        cleanup_check(&path, None, None).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn creature_check_finds_datapack_from_map_path() {
        let dir = std::env::temp_dir().join(format!("rme-cli-creatures-{}", std::process::id()));
        let world = dir.join("data-canary/world");
        std::fs::create_dir_all(world.join("../monster/mammals")).unwrap();
        std::fs::create_dir_all(dir.join("data-canary/npc")).unwrap();
        std::fs::write(
            dir.join("data-canary/monster/mammals/rat.lua"),
            "Game.createMonsterType(\"Rat\")\nmonster.outfit = { lookType = 21 }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("data-canary/npc/cipfried.xml"),
            "<npc name=\"Cipfried\"><look type=\"130\"/></npc>",
        )
        .unwrap();
        std::fs::write(
            dir.join("config.lua"),
            "dataPackDirectory = \"data-canary\"\n",
        )
        .unwrap();

        let mut map = Map {
            spawn_monster_file: Some(b"map-monster.xml".to_vec()),
            spawn_npc_file: Some(b"map-npc.xml".to_vec()),
            ..Map::default()
        };
        let creature = |name: &str| SpawnedCreature {
            name: name.to_owned(),
            spawn_time: 60,
            ..SpawnedCreature::default()
        };
        map.monster_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 2,
            creatures: vec![creature("Rat"), creature("Unknown Beast")],
            ..Default::default()
        });
        map.npc_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 1,
            creatures: vec![creature("cipfried")],
            ..Default::default()
        });
        rme_data::external::save_external_files(&map, &world).unwrap();
        let map_path = world.join("map.otbm");
        fs::write(&map_path, map.save_bytes()).unwrap();

        creature_check(&map_path, None, None).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn outfit_check_resolves_synthetic_outfits() {
        // Minimal protobuf: outfit 197, 2 layers, 4 directions,
        // 3 addon rows, 24 sprites; outfit 128 single-layer.
        fn varint(mut value: u64, out: &mut Vec<u8>) {
            loop {
                let byte = (value & 0x7F) as u8;
                value >>= 7;
                if value == 0 {
                    out.push(byte);
                    return;
                }
                out.push(byte | 0x80);
            }
        }
        fn field_varint(field: u64, value: u64, out: &mut Vec<u8>) {
            varint(field << 3, out);
            varint(value, out);
        }
        fn field_bytes(field: u64, bytes: &[u8], out: &mut Vec<u8>) {
            varint((field << 3) | 2, out);
            varint(bytes.len() as u64, out);
            out.extend_from_slice(bytes);
        }
        let outfit = |id: u64, layers: u64, pattern_y: u64, sprites: u64| {
            let mut info = Vec::new();
            field_varint(1, 4, &mut info);
            field_varint(2, pattern_y, &mut info);
            field_varint(3, 1, &mut info);
            field_varint(4, layers, &mut info);
            for sprite in 0..sprites {
                field_varint(5, 100 + sprite, &mut info);
            }
            let mut group = Vec::new();
            field_bytes(3, &info, &mut group);
            let mut outfit = Vec::new();
            field_varint(1, id, &mut outfit);
            field_bytes(2, &group, &mut outfit);
            outfit
        };
        let mut appearances = Vec::new();
        field_bytes(2, &outfit(197, 2, 3, 24), &mut appearances);
        field_bytes(2, &outfit(128, 1, 1, 4), &mut appearances);
        let dir = std::env::temp_dir().join(format!("rme-cli-outfit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("appearances.dat");
        fs::write(&path, &appearances).unwrap();
        outfit_check(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn animation_check_simulates_synthetic_appearances() {
        // Minimal protobuf: one object with a 2-phase ping-pong
        // animation (loop_type -1 is a 10-byte varint) and one still
        // object.
        fn varint(mut value: u64, out: &mut Vec<u8>) {
            loop {
                let byte = (value & 0x7F) as u8;
                value >>= 7;
                if value == 0 {
                    out.push(byte);
                    return;
                }
                out.push(byte | 0x80);
            }
        }
        fn field_varint(field: u64, value: u64, out: &mut Vec<u8>) {
            varint(field << 3, out);
            varint(value, out);
        }
        fn field_bytes(field: u64, bytes: &[u8], out: &mut Vec<u8>) {
            varint((field << 3) | 2, out);
            varint(bytes.len() as u64, out);
            out.extend_from_slice(bytes);
        }
        let phase = |min: u64, max: u64| {
            let mut bytes = Vec::new();
            field_varint(1, min, &mut bytes);
            field_varint(2, max, &mut bytes);
            bytes
        };
        let mut animation = Vec::new();
        field_varint(2, 0, &mut animation); // not synchronized
        field_varint(4, u64::MAX, &mut animation); // ping-pong
        field_bytes(6, &phase(100, 100), &mut animation);
        field_bytes(6, &phase(100, 200), &mut animation);
        let object = |id: u64, sprites: &[u64], animation: Option<&[u8]>| {
            let mut info = Vec::new();
            field_varint(1, 1, &mut info);
            field_varint(2, 1, &mut info);
            field_varint(3, 1, &mut info);
            field_varint(4, 1, &mut info);
            for sprite in sprites {
                field_varint(5, *sprite, &mut info);
            }
            if let Some(animation) = animation {
                field_bytes(6, animation, &mut info);
            }
            let mut group = Vec::new();
            field_bytes(3, &info, &mut group);
            let mut object = Vec::new();
            field_varint(1, id, &mut object);
            field_bytes(2, &group, &mut object);
            object
        };
        let mut appearances = Vec::new();
        field_bytes(
            1,
            &object(100, &[10, 11], Some(&animation)),
            &mut appearances,
        );
        field_bytes(1, &object(101, &[12], None), &mut appearances);

        let dir = std::env::temp_dir().join(format!("rme-cli-animation-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("appearances.dat");
        fs::write(&path, &appearances).unwrap();
        animation_check(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn replace_check_replaces_counts_and_undoes() {
        let dir = std::env::temp_dir().join(format!("rme-cli-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = Map::default();
        for x in 100..103 {
            let tile = map.tile_mut(Position::new(x, 100, 7));
            tile.ground = Some(rme_core::Item::new(4526));
            tile.items = vec![rme_core::Item {
                id: 1988,
                children: vec![rme_core::Item::new(2148)],
                ..rme_core::Item::default()
            }];
        }
        map.tile_mut(Position::new(100, 100, 7))
            .flags
            .insert(rme_core::TileFlags::PROTECTION_ZONE);
        let map_path = dir.join("map.otbm");
        fs::write(&map_path, map.save_bytes()).unwrap();
        let before = fs::read(&map_path).unwrap();

        // Explicit ids (container contents) and the auto-picked
        // most-frequent id; the input file is never modified.
        replace_check(&map_path, Some(2148), Some(2149)).unwrap();
        replace_check(&map_path, None, None).unwrap();
        assert!(replace_check(&map_path, Some(4526), Some(4526)).is_err());
        assert_eq!(fs::read(&map_path).unwrap(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn icon_check_counts_resolved_look_ids() {
        let dir = std::env::temp_dir().join(format!("rme-cli-icon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let materials = dir.join("materials.xml");
        fs::write(
            &materials,
            r#"<materials>
              <brush name="grass" type="ground" lookid="4515" z-order="3200">
                <item id="4526" chance="1"/>
              </brush>
              <brush name="stone wall" type="wall" server_lookid="1295">
                <wall type="vertical"><item id="1295"/></wall>
              </brush>
              <brush name="plain table" type="table" lookid="111" server_lookid="4242">
                <table align="center"><item id="4242"/></table>
              </brush>
            </materials>"#,
        )
        .unwrap();
        // Without an item database the wall's server_lookid cannot
        // resolve; ground and table (lookid fallback) still can.
        icon_check(&materials, None).unwrap();
        assert!(icon_check(&dir.join("missing.xml"), None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn building_check_scans_plans_and_undoes() {
        let dir = std::env::temp_dir().join(format!("rme-cli-building-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let materials = dir.join("materials.xml");
        let wall = |name: &str, base: u16| {
            format!(
                r#"<brush name="{name}" type="wall">
                  <wall type="horizontal"><item id="{base}" chance="100"/>
                    <door id="{}" type="normal" open="false"/></wall>
                  <wall type="vertical"><item id="{}" chance="100"/></wall>
                  <wall type="corner"><item id="{}" chance="100"/></wall>
                  <wall type="northeast diagonal"><item id="{}" chance="100"/></wall>
                  <wall type="southwest diagonal"><item id="{}" chance="100"/></wall>
                  <wall type="southeast diagonal"><item id="{}" chance="100"/></wall>
                  <wall type="pole"><item id="{}" chance="100"/></wall>
                </brush>"#,
                base + 10,
                base + 1,
                base + 2,
                base + 4,
                base + 5,
                base + 6,
                base + 3
            )
        };
        fs::write(
            &materials,
            format!(
                "<materials>{}{}<tileset name=\"Walls\"><terrain>\
                 <brush name=\"stone wall\"/><brush name=\"wooden wall\"/>\
                 </terrain></tileset></materials>",
                wall("stone wall", 100),
                wall("wooden wall", 300)
            ),
        )
        .unwrap();
        building_check(&materials, None, None).unwrap();
        building_check(&materials, Some("stone wall"), Some("wooden wall")).unwrap();
        assert!(building_check(&materials, Some("nope"), None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn bitmap_check_converts_and_undoes() {
        let dir = std::env::temp_dir().join(format!("rme-cli-bitmap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let materials = dir.join("materials.xml");
        let border = |id: u32, base: u32| {
            let edges = [
                "n", "e", "s", "w", "cnw", "cne", "csw", "cse", "dnw", "dne", "dse", "dsw",
            ];
            let items: String = edges
                .iter()
                .enumerate()
                .map(|(i, edge)| {
                    format!("<borderitem edge=\"{edge}\" item=\"{}\"/>", base + i as u32)
                })
                .collect();
            format!("<border id=\"{id}\">{items}</border>")
        };
        fs::write(
            &materials,
            format!(
                "<materials>{}{}\
                 <brush name=\"grass\" type=\"ground\" lookid=\"4515\" z-order=\"3200\">\
                   <item id=\"4515\" chance=\"1\"/><border align=\"outer\" id=\"2\"/></brush>\
                 <brush name=\"earth\" type=\"ground\" lookid=\"103\" z-order=\"2100\">\
                   <item id=\"103\" chance=\"1\"/><border align=\"outer\" id=\"16\"/></brush>\
                 </materials>",
                border(2, 4531),
                border(16, 4600),
            ),
        )
        .unwrap();
        bitmap_check(&materials, None, None).unwrap();
        bitmap_check(&materials, Some("earth"), Some("grass")).unwrap();
        assert!(bitmap_check(&materials, Some("nope"), None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn bitmap_image_check_decodes_and_converts() {
        let dir = std::env::temp_dir().join(format!("rme-cli-bitmap-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let materials = dir.join("materials.xml");
        fs::write(
            &materials,
            r#"<materials><brush name="grass" type="ground"><item id="4526" chance="1"/></brush></materials>"#,
        )
        .unwrap();
        let mut buffer = image::RgbaImage::new(3, 2);
        for (x, y, pixel) in [
            (0, 0, [0, 200, 0, 255]),
            (1, 0, [0, 200, 0, 255]),
            (2, 0, [0, 0, 0, 255]),
            (0, 1, [0, 200, 0, 255]),
            (1, 1, [255, 255, 255, 0]),
            (2, 1, [0, 200, 0, 255]),
        ] {
            buffer.put_pixel(x, y, image::Rgba(pixel));
        }
        for (name, format) in [
            ("image.png", image::ImageFormat::Png),
            ("image.bmp", image::ImageFormat::Bmp),
            ("image.jpg", image::ImageFormat::Jpeg),
        ] {
            let path = dir.join(name);
            image::DynamicImage::ImageRgba8(buffer.clone())
                .save_with_format(&path, format)
                .unwrap();
            bitmap_image_check(&path, &materials, None).unwrap();
        }
        assert!(bitmap_image_check(&materials, &materials, None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
