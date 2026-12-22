//! Port of `lua_api_algo.cpp` (`LuaAPI::registerAlgo`): the global
//! `algo` table. Semantics follow the original exactly, including
//! edges counting as walls in `cellularAutomata`, depositing eroded
//! sediment only on the droplet's node cell, and the seeded RNG
//! (see `mt19937` for the libstdc++ reference choice).
//!
//! Argument conversion follows sol2 (as in the `geo` port): `int`
//! parameters and `get_or` int options wrap out-of-range numbers
//! through a 64-bit integer instead of raising, and the
//! `sol::optional<...>` parameters (`options`, the
//! `generateRandomPoints` seed) treat a missing, nil or
//! wrongly-typed argument as absent. Only mlua's conversion error
//! messages differ from sol2's.

use mlua::{Lua, Result, Table};

use crate::mt19937::{seed_now, Mt19937};
use crate::table_helpers::{
    float_grid_to_table, get_or, get_or_sol_int, grid_dimensions_algo, grid_to_table,
    parse_points_i32, points_table, table_to_float_grid, table_to_grid, SolInt, SolOptionalInt,
    SolOptionalTable,
};

/// `std::max` / `std::min` on floats, whose NaN behavior differs
/// from `f32::max` / `f32::min` (they return the first argument
/// unless the comparison says otherwise).
fn cpp_max(a: f32, b: f32) -> f32 {
    if a < b {
        b
    } else {
        a
    }
}

fn cpp_min(a: f32, b: f32) -> f32 {
    if b < a {
        b
    } else {
        a
    }
}

/// One cellular-automata step over the interior only
/// (`generateCave`); border cells keep their values.
fn cave_step(grid: &[Vec<i32>], birth_limit: i32, death_limit: i32) -> Vec<Vec<i32>> {
    let height = grid.len();
    let width = grid.first().map_or(0, Vec::len);
    let mut new_grid = grid.to_vec();
    for y in 1..height.saturating_sub(1) {
        for x in 1..width.saturating_sub(1) {
            let mut neighbors = 0;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    if grid[(y as i32 + dy) as usize][(x as i32 + dx) as usize] == 1 {
                        neighbors += 1;
                    }
                }
            }
            new_grid[y][x] = if grid[y][x] == 1 {
                i32::from(neighbors >= death_limit)
            } else {
                i32::from(neighbors >= birth_limit)
            };
        }
    }
    new_grid
}

/// `LuaAPI::registerAlgo`.
pub fn register_algo(lua: &Lua) -> Result<()> {
    let algo = lua.create_table()?;

    algo.set(
        "cellularAutomata",
        lua.create_function(
            |lua, (input_grid, SolOptionalTable(options)): (Table, SolOptionalTable)| {
                let (mut width, mut height) = grid_dimensions_algo(&input_grid)?;
                let (mut iterations, mut birth_limit, mut death_limit) = (4, 4, 3);
                if let Some(opts) = &options {
                    iterations = get_or_sol_int(opts, "iterations", 4);
                    birth_limit = get_or_sol_int(opts, "birthLimit", 4);
                    death_limit = get_or_sol_int(opts, "deathLimit", 3);
                    width = get_or_sol_int(opts, "width", width);
                    height = get_or_sol_int(opts, "height", height);
                }
                if width <= 0 || height <= 0 {
                    return Ok(input_grid);
                }
                let mut grid = table_to_grid(&input_grid, width, height)?;
                for _ in 0..iterations {
                    let mut new_grid = grid.clone();
                    for y in 0..height {
                        for x in 0..width {
                            // 8-directional; out-of-bounds counts as wall.
                            let mut neighbors = 0;
                            for dy in -1..=1 {
                                for dx in -1..=1 {
                                    if dx == 0 && dy == 0 {
                                        continue;
                                    }
                                    let (nx, ny) = (x + dx, y + dy);
                                    if nx < 0
                                        || nx >= width
                                        || ny < 0
                                        || ny >= height
                                        || grid[ny as usize][nx as usize] == 1
                                    {
                                        neighbors += 1;
                                    }
                                }
                            }
                            new_grid[y as usize][x as usize] = if grid[y as usize][x as usize] == 1
                            {
                                i32::from(neighbors >= death_limit)
                            } else {
                                i32::from(neighbors >= birth_limit)
                            };
                        }
                    }
                    grid = new_grid;
                }
                grid_to_table(lua, &grid)
            },
        )?,
    )?;

    algo.set(
        "generateCave",
        lua.create_function(
            |lua,
             (SolInt(width), SolInt(height), SolOptionalTable(options)): (
                SolInt,
                SolInt,
                SolOptionalTable,
            )| {
                if width <= 0 || height <= 0 {
                    return lua.create_table();
                }
                let mut fill_probability = 0.45f32;
                let (mut iterations, mut birth_limit, mut death_limit) = (4, 4, 3);
                let mut seed = seed_now() as i32;
                if let Some(opts) = &options {
                    fill_probability = get_or(opts, "fillProbability", 0.45f32);
                    iterations = get_or_sol_int(opts, "iterations", 4);
                    birth_limit = get_or_sol_int(opts, "birthLimit", 4);
                    death_limit = get_or_sol_int(opts, "deathLimit", 3);
                    seed = get_or_sol_int(opts, "seed", seed);
                }
                let mut rng = Mt19937::new(seed as u32);
                let mut grid = vec![vec![0i32; width as usize]; height as usize];
                for y in 0..height {
                    for x in 0..width {
                        // Edges are always walls and consume no draw.
                        grid[y as usize][x as usize] =
                            if x == 0 || x == width - 1 || y == 0 || y == height - 1 {
                                1
                            } else {
                                i32::from(rng.uniform_real(0.0, 1.0) < fill_probability)
                            };
                    }
                }
                for _ in 0..iterations {
                    grid = cave_step(&grid, birth_limit, death_limit);
                }
                grid_to_table(lua, &grid)
            },
        )?,
    )?;

    algo.set(
        "erode",
        lua.create_function(
            |lua, (input_heightmap, SolOptionalTable(options)): (Table, SolOptionalTable)| {
                let (width, height) = grid_dimensions_algo(&input_heightmap)?;
                if width <= 2 || height <= 2 {
                    return Ok(input_heightmap);
                }
                let mut iterations = 50000;
                let mut erosion_radius = 3;
                let mut inertia = 0.05f32;
                let mut sediment_capacity = 4.0f32;
                let mut min_slope = 0.01f32;
                let mut erosion_speed = 0.3f32;
                let mut deposit_speed = 0.3f32;
                let mut evaporate_speed = 0.01f32;
                let mut gravity = 4.0f32;
                let mut seed = seed_now() as i32;
                let mut max_droplet_lifetime = 30;
                if let Some(opts) = &options {
                    iterations = get_or_sol_int(opts, "iterations", 50000);
                    erosion_radius = get_or_sol_int(opts, "erosionRadius", 3);
                    inertia = get_or(opts, "inertia", 0.05f32);
                    sediment_capacity = get_or(opts, "sedimentCapacity", 4.0f32);
                    min_slope = get_or(opts, "minSlope", 0.01f32);
                    erosion_speed = get_or(opts, "erosionSpeed", 0.3f32);
                    deposit_speed = get_or(opts, "depositSpeed", 0.3f32);
                    evaporate_speed = get_or(opts, "evaporateSpeed", 0.01f32);
                    gravity = get_or(opts, "gravity", 4.0f32);
                    seed = get_or_sol_int(opts, "seed", seed);
                    max_droplet_lifetime = get_or_sol_int(opts, "maxDropletLifetime", 30);
                }
                if erosion_radius < 0 {
                    erosion_radius = 0;
                }
                let mut heightmap = table_to_float_grid(&input_heightmap, width, height)?;
                let mut rng = Mt19937::new(seed as u32);

                // Erosion brush for the requested radius. The original
                // precomputes brushes for every radius up to it but only
                // ever reads this one, so building just it is invisible.
                // Radius 0 is the single center point with weight 1.
                let (brush_indices, brush_weights): (Vec<(i32, i32)>, Vec<f32>) = if erosion_radius
                    == 0
                {
                    (vec![(0, 0)], vec![1.0])
                } else {
                    let radius: i32 = erosion_radius;
                    let mut indices = Vec::new();
                    let mut weights = Vec::new();
                    let mut total_weight = 0.0f32;
                    for y in -radius..=radius {
                        for x in -radius..=radius {
                            let sqr_dst = x.wrapping_mul(x).wrapping_add(y.wrapping_mul(y)) as f32;
                            if sqr_dst <= radius.wrapping_mul(radius) as f32 {
                                indices.push((x, y));
                                let weight = 1.0 - sqr_dst.sqrt() / radius as f32;
                                weights.push(weight);
                                total_weight += weight;
                            }
                        }
                    }
                    if total_weight > 0.0 {
                        for weight in &mut weights {
                            *weight /= total_weight;
                        }
                    }
                    (indices, weights)
                };

                // Bilinear height; the fractional parts are taken before
                // the node is clamped, as in the original.
                let get_height = |heightmap: &[Vec<f32>], x: f32, y: f32| -> f32 {
                    let mut xi = x as i32;
                    let mut yi = y as i32;
                    let fx = x - xi as f32;
                    let fy = y - yi as f32;
                    xi = xi.clamp(0, width - 2);
                    yi = yi.clamp(0, height - 2);
                    let (xi, yi) = (xi as usize, yi as usize);
                    let h00 = heightmap[yi][xi];
                    let h10 = heightmap[yi][xi + 1];
                    let h01 = heightmap[yi + 1][xi];
                    let h11 = heightmap[yi + 1][xi + 1];
                    h00 * (1.0 - fx) * (1.0 - fy)
                        + h10 * fx * (1.0 - fy)
                        + h01 * (1.0 - fx) * fy
                        + h11 * fx * fy
                };
                let get_gradient = |heightmap: &[Vec<f32>], x: f32, y: f32| -> (f32, f32) {
                    let xi = (x as i32).clamp(1, width - 2) as usize;
                    let yi = (y as i32).clamp(1, height - 2) as usize;
                    (
                        (heightmap[yi][xi + 1] - heightmap[yi][xi - 1]) * 0.5,
                        (heightmap[yi + 1][xi] - heightmap[yi - 1][xi]) * 0.5,
                    )
                };

                for _ in 0..iterations {
                    let mut pos_x = rng.uniform_real(0.0, 1.0) * (width - 2) as f32 + 1.0;
                    let mut pos_y = rng.uniform_real(0.0, 1.0) * (height - 2) as f32 + 1.0;
                    let (mut dir_x, mut dir_y) = (0.0f32, 0.0f32);
                    let (mut speed, mut water, mut sediment) = (1.0f32, 1.0f32, 0.0f32);
                    for _ in 0..max_droplet_lifetime {
                        let node_x = pos_x as i32;
                        let node_y = pos_y as i32;
                        let (gx, gy) = get_gradient(&heightmap, pos_x, pos_y);
                        dir_x = dir_x * inertia - gx * (1.0 - inertia);
                        dir_y = dir_y * inertia - gy * (1.0 - inertia);
                        let len = (dir_x * dir_x + dir_y * dir_y).sqrt();
                        if len > 0.0 {
                            dir_x /= len;
                            dir_y /= len;
                        }
                        let new_pos_x = pos_x + dir_x;
                        let new_pos_y = pos_y + dir_y;
                        if new_pos_x < 1.0
                            || new_pos_x >= (width - 1) as f32
                            || new_pos_y < 1.0
                            || new_pos_y >= (height - 1) as f32
                        {
                            break;
                        }
                        let delta_height = get_height(&heightmap, new_pos_x, new_pos_y)
                            - get_height(&heightmap, pos_x, pos_y);
                        let capacity =
                            cpp_max(-delta_height, min_slope) * speed * water * sediment_capacity;
                        if sediment > capacity || delta_height > 0.0 {
                            let amount_to_deposit = if delta_height > 0.0 {
                                cpp_min(delta_height, sediment)
                            } else {
                                (sediment - capacity) * deposit_speed
                            };
                            sediment -= amount_to_deposit;
                            // Deposit lands on the node cell only, not
                            // bilinearly distributed.
                            let hx = node_x.clamp(0, width - 1) as usize;
                            let hy = node_y.clamp(0, height - 1) as usize;
                            heightmap[hy][hx] += amount_to_deposit;
                        } else {
                            let amount_to_erode =
                                cpp_min((capacity - sediment) * erosion_speed, -delta_height);
                            for (j, &(bx, by)) in brush_indices.iter().enumerate() {
                                let (ex, ey) = (node_x.wrapping_add(bx), node_y.wrapping_add(by));
                                if ex >= 0 && ex < width && ey >= 0 && ey < height {
                                    let weighted_erode = amount_to_erode * brush_weights[j];
                                    heightmap[ey as usize][ex as usize] -= weighted_erode;
                                    sediment += weighted_erode;
                                }
                            }
                        }
                        pos_x = new_pos_x;
                        pos_y = new_pos_y;
                        speed = cpp_max(0.0, speed * speed - delta_height * gravity).sqrt();
                        water *= 1.0 - evaporate_speed;
                    }
                }
                float_grid_to_table(lua, &heightmap)
            },
        )?,
    )?;

    algo.set(
        "thermalErode",
        lua.create_function(
            |lua, (input_heightmap, SolOptionalTable(options)): (Table, SolOptionalTable)| {
                let (width, height) = grid_dimensions_algo(&input_heightmap)?;
                if width <= 2 || height <= 2 {
                    return Ok(input_heightmap);
                }
                let mut iterations = 50;
                let mut talus_angle = 0.5f32;
                let mut erosion_amount = 0.5f32;
                if let Some(opts) = &options {
                    iterations = get_or_sol_int(opts, "iterations", 50);
                    talus_angle = get_or(opts, "talusAngle", 0.5f32);
                    erosion_amount = get_or(opts, "erosionAmount", 0.5f32);
                }
                let mut heightmap = table_to_float_grid(&input_heightmap, width, height)?;
                // Up, right, down, left; ties keep the first direction.
                let (dx, dy) = ([0, 1, 0, -1], [-1, 0, 1, 0]);
                for _ in 0..iterations {
                    let mut new_heightmap = heightmap.clone();
                    for y in 1..height - 1 {
                        for x in 1..width - 1 {
                            let current_height = heightmap[y as usize][x as usize];
                            let mut max_diff = 0.0f32;
                            let mut max_idx: Option<usize> = None;
                            for i in 0..4 {
                                let diff = current_height
                                    - heightmap[(y + dy[i]) as usize][(x + dx[i]) as usize];
                                if diff > max_diff {
                                    max_diff = diff;
                                    max_idx = Some(i);
                                }
                            }
                            if max_diff > talus_angle {
                                if let Some(i) = max_idx {
                                    let transfer = (max_diff - talus_angle) * erosion_amount * 0.5;
                                    new_heightmap[y as usize][x as usize] -= transfer;
                                    new_heightmap[(y + dy[i]) as usize][(x + dx[i]) as usize] +=
                                        transfer;
                                }
                            }
                        }
                    }
                    heightmap = new_heightmap;
                }
                float_grid_to_table(lua, &heightmap)
            },
        )?,
    )?;

    algo.set(
        "smooth",
        lua.create_function(
            |lua, (input_grid, SolOptionalTable(options)): (Table, SolOptionalTable)| {
                let (width, height) = grid_dimensions_algo(&input_grid)?;
                if width <= 2 || height <= 2 {
                    return Ok(input_grid);
                }
                let mut iterations = 1;
                let mut kernel_size = 3;
                if let Some(opts) = &options {
                    iterations = get_or_sol_int(opts, "iterations", 1);
                    kernel_size = get_or_sol_int(opts, "kernelSize", 3);
                }
                if kernel_size <= 0 {
                    return Ok(input_grid);
                }
                if kernel_size % 2 == 0 {
                    kernel_size = kernel_size.saturating_add(1);
                }
                let mut grid = table_to_float_grid(&input_grid, width, height)?;
                let radius = kernel_size / 2;
                for _ in 0..iterations {
                    let mut new_grid = grid.clone();
                    // Only cells a full kernel away from the border
                    // change; an oversized kernel changes nothing.
                    // Saturating: a kernel wider than the grid (up to
                    // i32::MAX) changes nothing instead of overflowing
                    // the bound, as the original's int bound wraps.
                    let mut y = radius;
                    while y < height.saturating_sub(radius) {
                        let mut x = radius;
                        while x < width.saturating_sub(radius) {
                            let mut sum = 0.0f32;
                            let mut count = 0i32;
                            for dy in -radius..=radius {
                                for dx in -radius..=radius {
                                    sum += grid[(y + dy) as usize][(x + dx) as usize];
                                    count += 1;
                                }
                            }
                            new_grid[y as usize][x as usize] = sum / count as f32;
                            x += 1;
                        }
                        y += 1;
                    }
                    grid = new_grid;
                }
                float_grid_to_table(lua, &grid)
            },
        )?,
    )?;

    algo.set(
        "voronoi",
        lua.create_function(
            |lua, (SolInt(width), SolInt(height), points): (SolInt, SolInt, Table)| {
                if width <= 0 || height <= 0 {
                    return lua.create_table();
                }
                let seed_points = parse_points_i32(&points)?;
                if seed_points.is_empty() {
                    return lua.create_table();
                }
                let mut grid = vec![vec![0i32; width as usize]; height as usize];
                for y in 0..height {
                    for x in 0..width {
                        let mut min_dist = f32::MAX;
                        let mut closest_region = 0;
                        for (i, &(px, py)) in seed_points.iter().enumerate() {
                            let dx = x.wrapping_sub(px) as f32;
                            let dy = y.wrapping_sub(py) as f32;
                            let dist = dx * dx + dy * dy;
                            // Strict <: ties keep the earlier region.
                            if dist < min_dist {
                                min_dist = dist;
                                closest_region = i as i32 + 1;
                            }
                        }
                        grid[y as usize][x as usize] = closest_region;
                    }
                }
                grid_to_table(lua, &grid)
            },
        )?,
    )?;

    algo.set(
        "generateRandomPoints",
        lua.create_function(
            |lua,
             (SolInt(width), SolInt(height), SolInt(count), SolOptionalInt(seed)): (
                SolInt,
                SolInt,
                SolInt,
                SolOptionalInt,
            )| {
                if width <= 0 || height <= 0 || count <= 0 {
                    return lua.create_table();
                }
                let mut rng = Mt19937::new(seed.unwrap_or_else(|| seed_now() as i32) as u32);
                let points: Vec<(i32, i32)> = (0..count)
                    .map(|_| {
                        (
                            rng.uniform_int(0, width - 1),
                            rng.uniform_int(0, height - 1),
                        )
                    })
                    .collect();
                points_table(lua, &points)
            },
        )?,
    )?;

    algo.set(
        "generateMaze",
        lua.create_function(
            |lua,
             (SolInt(mut width), SolInt(mut height), SolOptionalTable(options)): (
                SolInt,
                SolInt,
                SolOptionalTable,
            )| {
                if width <= 0 || height <= 0 {
                    return lua.create_table();
                }
                let mut seed = seed_now() as i32;
                if let Some(opts) = &options {
                    seed = get_or_sol_int(opts, "seed", seed);
                }
                let mut rng = Mt19937::new(seed as u32);
                // Make dimensions odd (decrement to stay within bounds).
                if width % 2 == 0 {
                    width -= 1;
                }
                if height % 2 == 0 {
                    height -= 1;
                }
                if width < 3 || height < 3 {
                    return lua.create_table();
                }
                let mut grid = vec![vec![1i32; width as usize]; height as usize];
                let (dx, dy) = ([0, 1, 0, -1], [-1, 0, 1, 0]);
                grid[1][1] = 0;
                let mut stack = vec![(1, 1)];
                while let Some((x, y)) = stack.pop() {
                    // Directions are reshuffled on every pop, even when
                    // no move follows, consuming RNG draws each time.
                    let mut dirs = [0, 1, 2, 3];
                    rng.shuffle(&mut dirs);
                    for dir in dirs {
                        let nx = x + dx[dir] * 2;
                        let ny = y + dy[dir] * 2;
                        if nx > 0
                            && nx < width - 1
                            && ny > 0
                            && ny < height - 1
                            && grid[ny as usize][nx as usize] == 1
                        {
                            grid[(y + dy[dir]) as usize][(x + dx[dir]) as usize] = 0;
                            grid[ny as usize][nx as usize] = 0;
                            stack.push((x, y));
                            stack.push((nx, ny));
                            break;
                        }
                    }
                }
                grid_to_table(lua, &grid)
            },
        )?,
    )?;

    algo.set(
        "generateDungeon",
        lua.create_function(
            |lua,
             (SolInt(width), SolInt(height), SolOptionalTable(options)): (
                SolInt,
                SolInt,
                SolOptionalTable,
            )| {
                if width <= 0 || height <= 0 {
                    return lua.create_table();
                }
                let mut min_room_size = 5;
                let mut max_room_size = 15;
                let mut seed = seed_now() as i32;
                let mut max_depth = 4;
                if let Some(opts) = &options {
                    min_room_size = get_or_sol_int(opts, "minRoomSize", 5);
                    max_room_size = get_or_sol_int(opts, "maxRoomSize", 15);
                    seed = get_or_sol_int(opts, "seed", seed);
                    max_depth = get_or_sol_int(opts, "maxDepth", 4);
                }
                min_room_size = min_room_size.max(1);
                max_room_size = max_room_size.max(min_room_size);
                let mut rng = Mt19937::new(seed as u32);
                let mut grid = vec![vec![1i32; width as usize]; height as usize];
                let mut rooms: Vec<(i32, i32, i32, i32)> = Vec::new();

                // BSP split; rooms are recorded in leaf-visit order.
                // The original recurses unbounded (a huge maxDepth with
                // tiny rooms overflows its stack); depth is capped here
                // so a bad script cannot crash the editor.
                #[allow(clippy::too_many_arguments)]
                fn split(
                    rng: &mut Mt19937,
                    rooms: &mut Vec<(i32, i32, i32, i32)>,
                    min_room_size: i32,
                    max_room_size: i32,
                    max_depth: i32,
                    x: i32,
                    y: i32,
                    w: i32,
                    h: i32,
                    depth: i32,
                ) {
                    if depth >= max_depth
                        || depth >= 512
                        || w < min_room_size.saturating_mul(2)
                        || h < min_room_size.saturating_mul(2)
                    {
                        // Saturating: an absurd minRoomSize (the
                        // original's int arithmetic overflows) simply
                        // leaves no room.
                        if w < min_room_size.saturating_add(2)
                            || h < min_room_size.saturating_add(2)
                        {
                            return;
                        }
                        let rw = rng.uniform_int(min_room_size, max_room_size.min(w - 2));
                        let rh = rng.uniform_int(min_room_size, max_room_size.min(h - 2));
                        let rx = rng.uniform_int(x + 1, x + w - rw - 1);
                        let ry = rng.uniform_int(y + 1, y + h - rh - 1);
                        rooms.push((rx, ry, rw, rh));
                        return;
                    }
                    let split_ratio = rng.uniform_real(0.3, 0.7);
                    // Short-circuit: the coin flip is only drawn when
                    // w == h.
                    let split_horizontal = w < h || (w == h && rng.next_u32() % 2 == 0);
                    if split_horizontal {
                        let split_y = y.wrapping_add((h as f32 * split_ratio) as i32);
                        split(
                            rng,
                            rooms,
                            min_room_size,
                            max_room_size,
                            max_depth,
                            x,
                            y,
                            w,
                            split_y - y,
                            depth + 1,
                        );
                        split(
                            rng,
                            rooms,
                            min_room_size,
                            max_room_size,
                            max_depth,
                            x,
                            split_y,
                            w,
                            y + h - split_y,
                            depth + 1,
                        );
                    } else {
                        let split_x = x.wrapping_add((w as f32 * split_ratio) as i32);
                        split(
                            rng,
                            rooms,
                            min_room_size,
                            max_room_size,
                            max_depth,
                            x,
                            y,
                            split_x - x,
                            h,
                            depth + 1,
                        );
                        split(
                            rng,
                            rooms,
                            min_room_size,
                            max_room_size,
                            max_depth,
                            split_x,
                            y,
                            x + w - split_x,
                            h,
                            depth + 1,
                        );
                    }
                }
                split(
                    &mut rng,
                    &mut rooms,
                    min_room_size,
                    max_room_size,
                    max_depth,
                    0,
                    0,
                    width,
                    height,
                    0,
                );

                for &(rx, ry, rw, rh) in &rooms {
                    for py in ry..ry.wrapping_add(rh) {
                        if py >= height {
                            break;
                        }
                        for px in rx..rx.wrapping_add(rw) {
                            if px >= width {
                                break;
                            }
                            if py >= 0 && px >= 0 {
                                grid[py as usize][px as usize] = 0;
                            }
                        }
                    }
                }
                // L-shaped corridors between consecutive room centers.
                for i in 1..rooms.len() {
                    let x1 = rooms[i - 1].0 + rooms[i - 1].2 / 2;
                    let y1 = rooms[i - 1].1 + rooms[i - 1].3 / 2;
                    let x2 = rooms[i].0 + rooms[i].2 / 2;
                    let y2 = rooms[i].1 + rooms[i].3 / 2;
                    if rng.next_u32() % 2 == 0 {
                        for x in x1.min(x2)..=x1.max(x2) {
                            if y1 >= 0 && y1 < height && x >= 0 && x < width {
                                grid[y1 as usize][x as usize] = 0;
                            }
                        }
                        for y in y1.min(y2)..=y1.max(y2) {
                            if y >= 0 && y < height && x2 >= 0 && x2 < width {
                                grid[y as usize][x2 as usize] = 0;
                            }
                        }
                    } else {
                        for y in y1.min(y2)..=y1.max(y2) {
                            if y >= 0 && y < height && x1 >= 0 && x1 < width {
                                grid[y as usize][x1 as usize] = 0;
                            }
                        }
                        for x in x1.min(x2)..=x1.max(x2) {
                            if y2 >= 0 && y2 < height && x >= 0 && x < width {
                                grid[y2 as usize][x as usize] = 0;
                            }
                        }
                    }
                }

                let result = lua.create_table()?;
                result.set("grid", grid_to_table(lua, &grid)?)?;
                let rooms_table = lua.create_table()?;
                for (i, &(rx, ry, rw, rh)) in rooms.iter().enumerate() {
                    let room = lua.create_table()?;
                    room.set("x", rx)?;
                    room.set("y", ry)?;
                    room.set("width", rw)?;
                    room.set("height", rh)?;
                    rooms_table.set(i + 1, room)?;
                }
                result.set("rooms", rooms_table)?;
                Ok(result)
            },
        )?,
    )?;

    lua.globals().set("algo", algo)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRELUDE: &str = r#"
        function pts(t)
            local parts = {}
            for i, p in ipairs(t) do parts[i] = p.x .. "," .. p.y end
            return table.concat(parts, ";")
        end
        function gridstr(g)
            local rows = {}
            for i, row in ipairs(g) do rows[i] = table.concat(row, ",") end
            return table.concat(rows, "/")
        end
        function gridbits(g)
            local rows = {}
            for i, row in ipairs(g) do rows[i] = table.concat(row) end
            return table.concat(rows, "\n")
        end
    "#;

    fn run(script: &str) {
        let lua = Lua::new();
        register_algo(&lua).unwrap();
        lua.load(format!("{PRELUDE}\n{script}"))
            .exec()
            .unwrap_or_else(|e| panic!("script failed: {e}\n{script}"));
    }

    #[test]
    fn cellular_automata() {
        run(r#"
            -- Out-of-bounds neighbors count as walls: corners of an
            -- empty grid are born, edge centers are not.
            assert(gridstr(algo.cellularAutomata({{0,0,0},{0,0,0},{0,0,0}},
                {iterations=1})) == "1,0,1/0,0,0/1,0,1")
            assert(gridstr(algo.cellularAutomata({{1,1,1},{1,0,1},{1,1,1}},
                {iterations=1})) == "1,1,1/1,1,1/1,1,1")
            -- Zero iterations converts without normalizing values.
            assert(gridstr(algo.cellularAutomata({{2,0},{0,3}}, {iterations=0}))
                == "2,0/0,3")
            -- width/height options override the grid's own size.
            assert(gridstr(algo.cellularAutomata({{1,1},{1,1}},
                {iterations=0, width=3, height=2})) == "1,1,0/1,1,0")
            -- ... and can give an empty grid dimensions.
            assert(gridstr(algo.cellularAutomata({}, {iterations=0, width=2, height=2}))
                == "0,0/0,0")
            local empty = {}
            assert(rawequal(algo.cellularAutomata(empty), empty))
            local flat = {5}
            assert(rawequal(algo.cellularAutomata(flat), flat))
        "#);
    }

    #[test]
    fn generate_cave_seeded() {
        // Expected grid from the g++ reference program.
        run(r#"
            local cave = algo.generateCave(24, 16, {seed=11, fillProbability=0.35})
            assert(gridbits(cave) == table.concat({
                "111111111111111111111111",
                "111111111111111111111111",
                "111111111111111111111111",
                "111111100001111111111111",
                "111111000000011111111111",
                "111111000000000111111111",
                "111111000000000111111111",
                "111111100000000111111111",
                "111111100000001111111111",
                "111111100000011111111111",
                "111111110000011111111111",
                "111111111000000001111111",
                "111111111110000000111111",
                "111111111111111001111111",
                "111111111111111111111111",
                "111111111111111111111111",
            }, "\n"))
            assert(#algo.generateCave(0, 5) == 0)
            assert(gridstr(algo.generateCave(1, 1, {seed=1})) == "1")
            assert(gridstr(algo.generateCave(2, 3, {seed=1})) == "1,1/1,1/1,1")
        "#);
    }

    #[test]
    fn erode_seeded_bits() {
        // Expected float bit patterns from the g++ reference program
        // (6x6 ramp (x+y)/10, 200 droplets, seed 4, other defaults).
        let lua = Lua::new();
        register_algo(&lua).unwrap();
        let grid: Table = lua
            .load(
                "local hm = {}\n\
                 for y = 0, 5 do hm[y+1] = {} for x = 0, 5 do hm[y+1][x+1] = (x+y)/10 end end\n\
                 return algo.erode(hm, {iterations=200, seed=4})",
            )
            .eval()
            .unwrap();
        let expected: [[u32; 6]; 6] = [
            [
                0xbe350065, 0xbef544c7, 0xbf69de34, 0xbf837aff, 0xbf1d2b20, 0x3d0136e2,
            ],
            [
                0xbf014618, 0x3fa894bb, 0xbf735938, 0x400f1d58, 0xbfa98983, 0xbef2462d,
            ],
            [
                0xbf581992, 0xbf8d8e06, 0xbf092390, 0xbfcd5dcf, 0xbf9bb056, 0xbfa0ebf8,
            ],
            [
                0xbf4e4fa7, 0x3fbcb184, 0x3e4bab0c, 0x400c023c, 0xc05c12b3, 0xbfbd7f09,
            ],
            [
                0xbea78bce, 0xbf9cacb2, 0xbee052f6, 0xbf638465, 0xc01b93e7, 0xbf838d0a,
            ],
            [
                0x3e73fb16, 0xbd7415df, 0xbf44af1a, 0xbf8d7576, 0xbf63753f, 0xbe207e96,
            ],
        ];
        for (y, row) in expected.iter().enumerate() {
            let lua_row: Table = grid.get(y + 1).unwrap();
            for (x, &bits) in row.iter().enumerate() {
                let value: f64 = lua_row.get(x + 1).unwrap();
                assert_eq!((value as f32).to_bits(), bits, "cell ({x}, {y})");
            }
        }
        run(r#"
            local small = {{1,2},{3,4}}
            assert(rawequal(algo.erode(small), small))
            local hm = {{0,0,0},{0,1,0},{0,0,0}}
            local out = algo.erode(hm, {iterations=10, seed=1, erosionRadius=0})
            assert(#out == 3 and math.type(out[1][1]) == "float")
        "#);
    }

    #[test]
    fn thermal_erode_and_smooth() {
        run(r#"
            -- Center sheds (1 - 0.5) * 0.5 * 0.5 = 0.125 to the
            -- first steepest neighbor (up).
            assert(gridstr(algo.thermalErode({{0,0,0},{0,1,0},{0,0,0}},
                {iterations=1})) == "0.0,0.125,0.0/0.0,0.875,0.0/0.0,0.0,0.0")
            local small = {{1,2},{3,4}}
            assert(rawequal(algo.thermalErode(small), small))
            assert(gridstr(algo.smooth({{0,0,0},{0,9,0},{0,0,0}}))
                == "0.0,0.0,0.0/0.0,1.0,0.0/0.0,0.0,0.0")
            -- Even kernel sizes round up; radius 2 leaves a 3x3 grid
            -- untouched (but converted to floats).
            assert(gridstr(algo.smooth({{0,0,0},{0,9,0},{0,0,0}}, {kernelSize=4}))
                == "0.0,0.0,0.0/0.0,9.0,0.0/0.0,0.0,0.0")
            local g = {{0,0,0},{0,9,0},{0,0,0}}
            assert(rawequal(algo.smooth(g, {kernelSize=0}), g))
            assert(rawequal(algo.smooth(small), small))
        "#);
    }

    #[test]
    fn voronoi_and_random_points() {
        run(r#"
            -- Ties keep the earlier region.
            assert(gridstr(algo.voronoi(3, 2, {{x=0,y=0},{x=2,y=0}})) == "1,1,2/1,1,2")
            assert(gridstr(algo.voronoi(3, 2, {{0,0},{2,0}})) == "1,1,2/1,1,2")
            assert(#algo.voronoi(3, 2, {}) == 0)
            assert(#algo.voronoi(0, 2, {{x=0,y=0}}) == 0)
            -- Expected points from the g++ reference program (x is
            -- drawn before y, matching the original's sequential
            -- point["x"] / point["y"] assignments).
            assert(pts(algo.generateRandomPoints(10, 8, 6, 42))
                == "3,6;9,1;7,6;5,4;1,3;1,0")
            assert(#algo.generateRandomPoints(10, 8, 0, 42) == 0)
            assert(#algo.generateRandomPoints(10, 8, 3) == 3)
        "#);
    }

    #[test]
    fn generate_maze_seeded() {
        // Expected grids from the g++ reference program.
        run(r#"
            assert(gridbits(algo.generateMaze(11, 9, {seed=5})) == table.concat({
                "11111111111",
                "10001000001",
                "11101011101",
                "10001000101",
                "10111111101",
                "10100000001",
                "10111011101",
                "10000010001",
                "11111111111",
            }, "\n"))
            -- Even dimensions decrement to odd.
            assert(gridbits(algo.generateMaze(10, 8, {seed=5})) == table.concat({
                "111111111",
                "100010001",
                "111010101",
                "100010101",
                "101111101",
                "100000001",
                "111111111",
            }, "\n"))
            assert(#algo.generateMaze(2, 2, {seed=5}) == 0)
            assert(gridbits(algo.generateMaze(3, 3, {seed=5})) == "111\n101\n111")
        "#);
    }

    #[test]
    fn generate_dungeon_seeded() {
        // Expected rooms and grid from the g++ reference program.
        run(r#"
            local d = algo.generateDungeon(40, 30, {seed=9})
            local rooms = {}
            for i, r in ipairs(d.rooms) do
                rooms[i] = r.x .. "," .. r.y .. "," .. r.width .. "," .. r.height
            end
            assert(table.concat(rooms, ";") ==
                "1,7,7,5;2,14,5,5;6,21,5,5;17,7,6,5;26,5,7,5;14,14,6,6;13,23,14,6;31,15,7,8")
            assert(gridbits(d.grid) == table.concat({
                "1111111111111111111111111111111111111111",
                "1111111111111111111111111111111111111111",
                "1111111111111111111111111111111111111111",
                "1111111111111111111111111111111111111111",
                "1111111111111111111111111111111111111111",
                "1111111111111111111111111100000001111111",
                "1111111111111111111111111100000001111111",
                "1000000011111111100000000000000001111111",
                "1000000011111111100000011100000001111111",
                "1000000000000000000000000000000001111111",
                "1000000001111111100000011111111111111111",
                "1000000001111111100000011111111111111111",
                "1111011101111111101111111111111111111111",
                "1111011101111111101111111111111111111111",
                "1100000101111100000011111111111111111111",
                "1100000101111100000011111111111000000011",
                "1100000101111100000011111111111000000011",
                "1100000101111100000011111111111000000011",
                "1100000101111100000011111111111000000011",
                "1111011101111100000000000000000000000011",
                "1111011101111111101101111111111000000011",
                "1111010000011111101101111111111000000011",
                "1111010000011111101101111111111000000011",
                "1111000000011000000000000001111111111111",
                "1111110000011000000000000001111111111111",
                "1111110000011000000000000001111111111111",
                "1111111111111000000000000001111111111111",
                "1111111111111000000000000001111111111111",
                "1111111111111000000000000001111111111111",
                "1111111111111111111111111111111111111111",
            }, "\n"))
            assert(#algo.generateDungeon(0, 10) == 0)
            -- Too small for any room: solid walls, no rooms.
            local tiny = algo.generateDungeon(4, 4, {seed=1})
            assert(#tiny.rooms == 0)
            assert(gridbits(tiny.grid) == "1111\n1111\n1111\n1111")
        "#);
    }

    #[test]
    fn sol_conversion_semantics() {
        run(r#"
            -- sol::optional<...>: a wrongly-typed options/seed
            -- argument is absent, not an error.
            assert(gridstr(algo.generateCave(1, 1, true)) == "1")
            assert(gridbits(algo.generateMaze(3, 3, "x")) == "111\n101\n111")
            assert(#algo.generateDungeon(4, 4, true).rooms == 0)
            assert(gridstr(algo.smooth({{0,0,0},{0,9,0},{0,0,0}}, "x"))
                == "0.0,0.0,0.0/0.0,1.0,0.0/0.0,0.0,0.0")
            assert(#algo.generateRandomPoints(10, 8, 3, "x") == 3)
            assert(#algo.generateRandomPoints(10, 8, 3, true) == 3)
            assert(#algo.generateRandomPoints(10, 8, 3, {}) == 3)
            -- sol2 int conversion wraps out-of-range numbers
            -- through a 64-bit integer, truncates floats and
            -- converts numeric strings, in arguments and in
            -- get_or options alike.
            assert(gridstr(algo.generateCave(4294967297.0, 1, {seed=1})) == "1")
            assert(gridstr(algo.generateCave("3", 1.9, {seed=1})) == "1,1,1")
            assert(gridstr(algo.voronoi(4294967299.0, 1, {{x=0,y=0}})) == "1,1,1")
            assert(#algo.generateRandomPoints(10, 8, 4294967296.0, 42) == 0)
            assert(pts(algo.generateRandomPoints(10, 8, 6, "42"))
                == "3,6;9,1;7,6;5,4;1,3;1,0")
            assert(pts(algo.generateRandomPoints(10, 8, 6, 4294967338.0))
                == "3,6;9,1;7,6;5,4;1,3;1,0")
            assert(gridstr(algo.cellularAutomata({{2,0},{0,3}},
                {iterations=4294967296.0})) == "2,0/0,3")
            assert(gridstr(algo.cellularAutomata({{1,1},{1,1}},
                {iterations="0", width=4294967298.0, height=2})) == "1,1/1,1")
            assert(gridbits(algo.generateMaze(11, 9, {seed=4294967301.0}))
                == gridbits(algo.generateMaze(11, 9, {seed=5})))
            assert(gridstr(algo.smooth({{0,0,0},{0,9,0},{0,0,0}},
                {kernelSize=4294967299.0})) == "0.0,0.0,0.0/0.0,1.0,0.0/0.0,0.0,0.0")
            assert(#algo.generateDungeon(40, 30,
                {seed=9, maxDepth=4294967296.0}).rooms == 1)
            -- Float options and float-grid cells convert numeric
            -- strings (lua_tonumber); a boolean cell still raises,
            -- as a boolean int argument does.
            assert(gridstr(algo.thermalErode({{0,0,0},{0,1,0},{0,0,0}},
                {iterations=1, talusAngle="0.5"}))
                == "0.0,0.125,0.0/0.0,0.875,0.0/0.0,0.0,0.0")
            assert(gridstr(algo.smooth({{"0","0","0"},{"0","9","0"},{"0","0","0"}}))
                == "0.0,0.0,0.0/0.0,1.0,0.0/0.0,0.0,0.0")
            assert(not pcall(algo.erode, {{0,0,0},{0,true,0},{0,0,0}},
                {iterations=1, seed=1}))
            assert(not pcall(algo.generateCave, true, 5))
            assert(not pcall(algo.voronoi, 3, 2, true))
            -- Absurd sizes the original's int arithmetic overflows
            -- on leave the grid/rooms untouched instead of wrapping.
            assert(gridstr(algo.smooth({{0,0,0},{0,9,0},{0,0,0}},
                {kernelSize=2147483647})) == "0.0,0.0,0.0/0.0,9.0,0.0/0.0,0.0,0.0")
            assert(#algo.generateDungeon(40, 30,
                {seed=9, minRoomSize=2147483647}).rooms == 0)
        "#);
    }
}
