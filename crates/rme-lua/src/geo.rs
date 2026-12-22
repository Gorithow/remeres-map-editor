//! Port of `lua_api_geo.cpp` (`LuaAPI::registerGeo`): the global
//! `geo` table. Semantics follow the original exactly, including
//! duplicate points from the midpoint circle/ellipse/rectangle
//! outlines, 1-based flood-fill coordinates, and the seeded RNG
//! (see `mt19937` for the libstdc++ reference choice).
//!
//! Argument conversion follows sol2: `int` parameters wrap
//! out-of-range numbers instead of raising, and the
//! `sol::optional<...>` parameters (`steps`, `options`) treat a
//! missing, nil or wrongly-typed argument as absent. Only mlua's
//! conversion error messages differ from sol2's.

use std::collections::VecDeque;

use mlua::{Lua, Result, Table};

use crate::mt19937::{seed_now, Mt19937};
use crate::table_helpers::{
    get_or, get_or_sol_int, grid_dimensions_geo, parse_points3_f32, parse_points_f32,
    parse_points_i32, point3_table, points_table, table_to_grid, SolInt, SolOptionalInt,
    SolOptionalTable,
};

fn bresenham(x1: i32, y1: i32, x2: i32, y2: i32) -> Vec<(i32, i32)> {
    let dx = x2.wrapping_sub(x1).wrapping_abs();
    let dy = y2.wrapping_sub(y1).wrapping_abs();
    let sx = if x1 < x2 { 1 } else { -1 };
    let sy = if y1 < y2 { 1 } else { -1 };
    let mut err = dx.wrapping_sub(dy);
    let (mut x, mut y) = (x1, y1);
    let mut points = Vec::new();
    loop {
        points.push((x, y));
        if x == x2 && y == y2 {
            break;
        }
        let e2 = 2i32.wrapping_mul(err);
        if e2 > -dy {
            err = err.wrapping_sub(dy);
            x = x.wrapping_add(sx);
        }
        if e2 < dx {
            err = err.wrapping_add(dx);
            y = y.wrapping_add(sy);
        }
    }
    points
}

fn option_bool(options: &Option<Table>, key: &str) -> bool {
    options
        .as_ref()
        .is_some_and(|opts| get_or(opts, key, false))
}

/// `LuaAPI::registerGeo`.
pub fn register_geo(lua: &Lua) -> Result<()> {
    let geo = lua.create_table()?;

    geo.set(
        "bresenhamLine",
        lua.create_function(|lua, (SolInt(x1), SolInt(y1), SolInt(x2), SolInt(y2))| {
            points_table(lua, &bresenham(x1, y1, x2, y2))
        })?,
    )?;

    geo.set(
        "bresenhamLine3d",
        lua.create_function(
            |lua, (SolInt(x1), SolInt(y1), SolInt(z1), SolInt(x2), SolInt(y2), SolInt(z2))| {
                let dx = x2.wrapping_sub(x1).wrapping_abs();
                let dy = y2.wrapping_sub(y1).wrapping_abs();
                let dz = z2.wrapping_sub(z1).wrapping_abs();
                let sx = if x1 < x2 { 1 } else { -1 };
                let sy = if y1 < y2 { 1 } else { -1 };
                let sz = if z1 < z2 { 1 } else { -1 };
                // Driving axis is the one with greatest delta.
                let dm = dx.max(dy).max(dz);
                let (mut x, mut y, mut z) = (x1, y1, z1);
                let (mut x_err, mut y_err, mut z_err) = (dm / 2, dm / 2, dm / 2);
                let result = lua.create_table()?;
                let mut index = 1;
                let mut step = 0;
                while step <= dm {
                    result.set(index, point3_table(lua, x, y, z)?)?;
                    index += 1;
                    x_err = x_err.wrapping_sub(dx);
                    y_err = y_err.wrapping_sub(dy);
                    z_err = z_err.wrapping_sub(dz);
                    if x_err < 0 {
                        x_err = x_err.wrapping_add(dm);
                        x = x.wrapping_add(sx);
                    }
                    if y_err < 0 {
                        y_err = y_err.wrapping_add(dm);
                        y = y.wrapping_add(sy);
                    }
                    if z_err < 0 {
                        z_err = z_err.wrapping_add(dm);
                        z = z.wrapping_add(sz);
                    }
                    step += 1;
                }
                Ok(result)
            },
        )?,
    )?;

    geo.set(
        "bezierCurve",
        lua.create_function(
            |lua, (control_points, SolOptionalInt(steps)): (Table, SolOptionalInt)| {
                let num_steps = steps.unwrap_or(20);
                let points = parse_points_f32(&control_points, true)?;
                let result = lua.create_table()?;
                if points.len() < 2 {
                    return Ok(result);
                }
                let mut index = 1;
                let mut i = 0;
                while i <= num_steps {
                    // steps == 0 divides 0/0: one NaN point, as in the
                    // original. Negative steps produce no points.
                    let t = i as f32 / num_steps as f32;
                    let mut temp = points.clone();
                    while temp.len() > 1 {
                        temp = temp
                            .windows(2)
                            .map(|pair| {
                                (
                                    pair[0].0 + t * (pair[1].0 - pair[0].0),
                                    pair[0].1 + t * (pair[1].1 - pair[0].1),
                                )
                            })
                            .collect();
                    }
                    // std::round returns float; keep the Lua float
                    // subtype even for integral coordinates.
                    let point = lua.create_table()?;
                    point.set("x", temp[0].0.round())?;
                    point.set("y", temp[0].1.round())?;
                    result.set(index, point)?;
                    index += 1;
                    i += 1;
                }
                Ok(result)
            },
        )?,
    )?;

    geo.set(
        "bezierCurve3d",
        lua.create_function(
            |lua, (control_points, SolOptionalInt(steps)): (Table, SolOptionalInt)| {
                let num_steps = steps.unwrap_or(20);
                // No [1]/[2]/[3] array fallback here, unlike the 2D
                // version: array-form points all read as (0, 0, 0).
                let points = parse_points3_f32(&control_points)?;
                let result = lua.create_table()?;
                if points.len() < 2 {
                    return Ok(result);
                }
                let mut index = 1;
                let mut i = 0;
                while i <= num_steps {
                    let t = i as f32 / num_steps as f32;
                    let mut temp = points.clone();
                    while temp.len() > 1 {
                        temp = temp
                            .windows(2)
                            .map(|pair| {
                                (
                                    pair[0].0 + t * (pair[1].0 - pair[0].0),
                                    pair[0].1 + t * (pair[1].1 - pair[0].1),
                                    pair[0].2 + t * (pair[1].2 - pair[0].2),
                                )
                            })
                            .collect();
                    }
                    let point = lua.create_table()?;
                    point.set("x", temp[0].0.round())?;
                    point.set("y", temp[0].1.round())?;
                    point.set("z", temp[0].2.round())?;
                    result.set(index, point)?;
                    index += 1;
                    i += 1;
                }
                Ok(result)
            },
        )?,
    )?;

    geo.set(
        "floodFill",
        lua.create_function(
            |lua,
             (
                input_grid,
                SolInt(start_x),
                SolInt(start_y),
                SolInt(new_value),
                SolOptionalTable(options),
            ): (Table, SolInt, SolInt, SolInt, SolOptionalTable)| {
                let (width, height) = grid_dimensions_geo(&input_grid)?;
                if width <= 0 || height <= 0 {
                    return Ok(input_grid);
                }
                let eight_connected = option_bool(&options, "eightConnected");
                let mut grid = table_to_grid(&input_grid, width, height)?;
                // Adjust for 1-indexed Lua.
                let (sx, sy) = (start_x.wrapping_sub(1), start_y.wrapping_sub(1));
                if sx < 0 || sx >= width || sy < 0 || sy >= height {
                    return Ok(input_grid);
                }
                let old_value = grid[sy as usize][sx as usize];
                if old_value == new_value {
                    return Ok(input_grid);
                }
                let (dx, dy): (&[i32], &[i32]) = if eight_connected {
                    (&[0, 1, 1, 1, 0, -1, -1, -1], &[-1, -1, 0, 1, 1, 1, 0, -1])
                } else {
                    (&[0, 1, 0, -1], &[-1, 0, 1, 0])
                };
                let mut queue = VecDeque::from([(sx, sy)]);
                while let Some((cx, cy)) = queue.pop_front() {
                    if cx < 0 || cx >= width || cy < 0 || cy >= height {
                        continue;
                    }
                    if grid[cy as usize][cx as usize] != old_value {
                        continue;
                    }
                    grid[cy as usize][cx as usize] = new_value;
                    for i in 0..dx.len() {
                        let (nx, ny) = (cx + dx[i], cy + dy[i]);
                        if nx >= 0
                            && nx < width
                            && ny >= 0
                            && ny < height
                            && grid[ny as usize][nx as usize] == old_value
                        {
                            queue.push_back((nx, ny));
                        }
                    }
                }
                crate::table_helpers::grid_to_table(lua, &grid)
            },
        )?,
    )?;

    geo.set(
        "getFloodFillPositions",
        lua.create_function(
            |lua,
             (input_grid, SolInt(start_x), SolInt(start_y), SolOptionalTable(options)): (
                Table,
                SolInt,
                SolInt,
                SolOptionalTable,
            )| {
                let result = lua.create_table()?;
                let (width, height) = grid_dimensions_geo(&input_grid)?;
                if width <= 0 || height <= 0 {
                    return Ok(result);
                }
                let eight_connected = option_bool(&options, "eightConnected");
                let grid = table_to_grid(&input_grid, width, height)?;
                let (sx, sy) = (start_x.wrapping_sub(1), start_y.wrapping_sub(1));
                if sx < 0 || sx >= width || sy < 0 || sy >= height {
                    return Ok(result);
                }
                let target_value = grid[sy as usize][sx as usize];
                let mut visited = vec![vec![false; width as usize]; height as usize];
                let (dx, dy): (&[i32], &[i32]) = if eight_connected {
                    (&[0, 1, 1, 1, 0, -1, -1, -1], &[-1, -1, 0, 1, 1, 1, 0, -1])
                } else {
                    (&[0, 1, 0, -1], &[-1, 0, 1, 0])
                };
                let mut queue = VecDeque::from([(sx, sy)]);
                visited[sy as usize][sx as usize] = true;
                let mut index = 1;
                while let Some((cx, cy)) = queue.pop_front() {
                    result.set(
                        index,
                        crate::table_helpers::point_table(lua, cx + 1, cy + 1)?,
                    )?;
                    index += 1;
                    for i in 0..dx.len() {
                        let (nx, ny) = (cx + dx[i], cy + dy[i]);
                        if nx >= 0
                            && nx < width
                            && ny >= 0
                            && ny < height
                            && !visited[ny as usize][nx as usize]
                            && grid[ny as usize][nx as usize] == target_value
                        {
                            visited[ny as usize][nx as usize] = true;
                            queue.push_back((nx, ny));
                        }
                    }
                }
                Ok(result)
            },
        )?,
    )?;

    geo.set(
        "circle",
        lua.create_function(
            |lua,
             (SolInt(center_x), SolInt(center_y), SolInt(radius), SolOptionalTable(options)): (
                SolInt,
                SolInt,
                SolInt,
                SolOptionalTable,
            )| {
                let filled = option_bool(&options, "filled");
                let mut points = Vec::new();
                if filled {
                    for y in radius.wrapping_neg()..=radius {
                        for x in radius.wrapping_neg()..=radius {
                            if x.wrapping_mul(x).wrapping_add(y.wrapping_mul(y))
                                <= radius.wrapping_mul(radius)
                            {
                                points.push((center_x.wrapping_add(x), center_y.wrapping_add(y)));
                            }
                        }
                    }
                } else {
                    // Midpoint circle; all 8 octant points are
                    // emitted unconditionally, duplicates included.
                    let (mut x, mut y, mut err) = (radius, 0, 0);
                    while x >= y {
                        points.extend([
                            (center_x.wrapping_add(x), center_y.wrapping_add(y)),
                            (center_x.wrapping_add(y), center_y.wrapping_add(x)),
                            (center_x.wrapping_sub(y), center_y.wrapping_add(x)),
                            (center_x.wrapping_sub(x), center_y.wrapping_add(y)),
                            (center_x.wrapping_sub(x), center_y.wrapping_sub(y)),
                            (center_x.wrapping_sub(y), center_y.wrapping_sub(x)),
                            (center_x.wrapping_add(y), center_y.wrapping_sub(x)),
                            (center_x.wrapping_add(x), center_y.wrapping_sub(y)),
                        ]);
                        y += 1;
                        if err <= 0 {
                            err += 2 * y + 1;
                        } else {
                            x -= 1;
                            err += 2 * (y - x) + 1;
                        }
                    }
                }
                points_table(lua, &points)
            },
        )?,
    )?;

    geo.set(
        "ellipse",
        lua.create_function(
            |lua,
             (
                SolInt(center_x),
                SolInt(center_y),
                SolInt(radius_x),
                SolInt(radius_y),
                SolOptionalTable(options),
            ): (SolInt, SolInt, SolInt, SolInt, SolOptionalTable)| {
                let filled = option_bool(&options, "filled");
                let mut points = Vec::new();
                if filled {
                    for y in radius_y.wrapping_neg()..=radius_y {
                        for x in radius_x.wrapping_neg()..=radius_x {
                            // A zero radius divides by zero here and
                            // the NaN comparison keeps the result
                            // empty, as in the original.
                            let dx = x as f32 / radius_x as f32;
                            let dy = y as f32 / radius_y as f32;
                            if dx * dx + dy * dy <= 1.0 {
                                points.push((center_x.wrapping_add(x), center_y.wrapping_add(y)));
                            }
                        }
                    }
                } else {
                    // Midpoint ellipse, 4 quadrant points each step,
                    // duplicates included.
                    let rx2 = radius_x.wrapping_mul(radius_x);
                    let ry2 = radius_y.wrapping_mul(radius_y);
                    let two_rx2 = 2i32.wrapping_mul(rx2);
                    let two_ry2 = 2i32.wrapping_mul(ry2);
                    let (mut x, mut y) = (0, radius_y);
                    let (mut px, mut py) = (0, two_rx2.wrapping_mul(y));
                    let add_points = |points: &mut Vec<(i32, i32)>, ex: i32, ey: i32| {
                        points.extend([
                            (center_x.wrapping_add(ex), center_y.wrapping_add(ey)),
                            (center_x.wrapping_sub(ex), center_y.wrapping_add(ey)),
                            (center_x.wrapping_add(ex), center_y.wrapping_sub(ey)),
                            (center_x.wrapping_sub(ex), center_y.wrapping_sub(ey)),
                        ]);
                    };
                    // Region 1. The decision parameter mixes int
                    // and double arithmetic in the original; the
                    // casts below keep that exact.
                    let mut p = (ry2.wrapping_sub(rx2.wrapping_mul(radius_y)) as f64
                        + 0.25 * rx2 as f64) as i32;
                    while px < py {
                        add_points(&mut points, x, y);
                        x += 1;
                        px = px.wrapping_add(two_ry2);
                        if p < 0 {
                            p = p.wrapping_add(ry2).wrapping_add(px);
                        } else {
                            y -= 1;
                            py = py.wrapping_sub(two_rx2);
                            p = p.wrapping_add(ry2).wrapping_add(px).wrapping_sub(py);
                        }
                    }
                    // Region 2.
                    p = (ry2 as f64 * (x as f64 + 0.5) * (x as f64 + 0.5)
                        + rx2.wrapping_mul(y - 1).wrapping_mul(y - 1) as f64
                        - rx2.wrapping_mul(ry2) as f64) as i32;
                    while y >= 0 {
                        add_points(&mut points, x, y);
                        y -= 1;
                        py = py.wrapping_sub(two_rx2);
                        if p > 0 {
                            p = p.wrapping_add(rx2).wrapping_sub(py);
                        } else {
                            x += 1;
                            px = px.wrapping_add(two_ry2);
                            p = p.wrapping_add(rx2).wrapping_sub(py).wrapping_add(px);
                        }
                    }
                }
                points_table(lua, &points)
            },
        )?,
    )?;

    geo.set(
        "rectangle",
        lua.create_function(
            |lua,
             (SolInt(x1), SolInt(y1), SolInt(x2), SolInt(y2), SolOptionalTable(options)): (
                SolInt,
                SolInt,
                SolInt,
                SolInt,
                SolOptionalTable,
            )| {
                let filled = option_bool(&options, "filled");
                let (min_x, max_x) = (x1.min(x2), x1.max(x2));
                let (min_y, max_y) = (y1.min(y2), y1.max(y2));
                let mut points = Vec::new();
                if filled {
                    for y in min_y..=max_y {
                        for x in min_x..=max_x {
                            points.push((x, y));
                        }
                    }
                } else {
                    // Top/bottom pairs per column, then left/right
                    // pairs per interior row; degenerate rectangles
                    // emit duplicates.
                    for x in min_x..=max_x {
                        points.push((x, min_y));
                        points.push((x, max_y));
                    }
                    let mut y = min_y.wrapping_add(1);
                    while y < max_y {
                        points.push((min_x, y));
                        points.push((max_x, y));
                        y += 1;
                    }
                }
                points_table(lua, &points)
            },
        )?,
    )?;

    geo.set(
        "polygon",
        // The options argument is accepted and ignored, as in the
        // original.
        lua.create_function(
            |lua, (vertices, SolOptionalTable(_options)): (Table, SolOptionalTable)| {
                let verts = parse_points_i32(&vertices)?;
                let mut points = Vec::new();
                if verts.len() >= 3 {
                    for i in 0..verts.len() {
                        let (x1, y1) = verts[i];
                        let (x2, y2) = verts[(i + 1) % verts.len()];
                        points.extend(bresenham(x1, y1, x2, y2));
                    }
                }
                points_table(lua, &points)
            },
        )?,
    )?;

    geo.set(
        "distance",
        lua.create_function(|_, (x1, y1, x2, y2): (f32, f32, f32, f32)| {
            let (dx, dy) = (x2 - x1, y2 - y1);
            Ok((dx * dx + dy * dy).sqrt())
        })?,
    )?;
    geo.set(
        "distanceSq",
        lua.create_function(|_, (x1, y1, x2, y2): (f32, f32, f32, f32)| {
            let (dx, dy) = (x2 - x1, y2 - y1);
            Ok(dx * dx + dy * dy)
        })?,
    )?;
    geo.set(
        "distanceManhattan",
        lua.create_function(|_, (SolInt(x1), SolInt(y1), SolInt(x2), SolInt(y2))| {
            Ok(x2
                .wrapping_sub(x1)
                .wrapping_abs()
                .wrapping_add(y2.wrapping_sub(y1).wrapping_abs()))
        })?,
    )?;
    geo.set(
        "distanceChebyshev",
        lua.create_function(|_, (SolInt(x1), SolInt(y1), SolInt(x2), SolInt(y2))| {
            Ok(x2
                .wrapping_sub(x1)
                .wrapping_abs()
                .max(y2.wrapping_sub(y1).wrapping_abs()))
        })?,
    )?;

    geo.set(
        "pointInCircle",
        lua.create_function(|_, (px, py, cx, cy, radius): (f32, f32, f32, f32, f32)| {
            let (dx, dy) = (px - cx, py - cy);
            Ok(dx * dx + dy * dy <= radius * radius)
        })?,
    )?;
    geo.set(
        "pointInRectangle",
        lua.create_function(
            |_, (px, py, x1, y1, x2, y2): (f32, f32, f32, f32, f32, f32)| {
                Ok(px >= x1.min(x2) && px <= x1.max(x2) && py >= y1.min(y2) && py <= y1.max(y2))
            },
        )?,
    )?;
    geo.set(
        "pointInPolygon",
        lua.create_function(|_, (px, py, vertices): (f32, f32, Table)| {
            let verts = parse_points_f32(&vertices, true)?;
            if verts.len() < 3 {
                return Ok(false);
            }
            let mut inside = false;
            let n = verts.len();
            let mut j = n - 1;
            for i in 0..n {
                let (xi, yi) = verts[i];
                let (xj, yj) = verts[j];
                if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
                    inside = !inside;
                }
                j = i;
            }
            Ok(inside)
        })?,
    )?;

    geo.set(
        "randomScatter",
        lua.create_function(
            |lua,
             (
                SolInt(x1),
                SolInt(y1),
                SolInt(x2),
                SolInt(y2),
                SolInt(count),
                SolOptionalTable(options),
            ): (SolInt, SolInt, SolInt, SolInt, SolInt, SolOptionalTable)| {
                let mut seed = seed_now() as i32;
                let mut min_distance: i32 = 0;
                if let Some(opts) = &options {
                    seed = get_or_sol_int(opts, "seed", seed);
                    min_distance = get_or_sol_int(opts, "minDistance", 0);
                }
                let mut rng = Mt19937::new(seed as u32);
                let mut points: Vec<(i32, i32)> = Vec::new();
                let mut attempts = 0i32;
                let max_attempts = count.wrapping_mul(100);
                while (points.len() as i64) < i64::from(count) && attempts < max_attempts {
                    attempts += 1;
                    let x = rng.uniform_int(x1.min(x2), x1.max(x2));
                    let y = rng.uniform_int(y1.min(y2), y1.max(y2));
                    let mut valid = true;
                    if min_distance > 0 {
                        for &(px, py) in &points {
                            let dx = x.wrapping_sub(px);
                            let dy = y.wrapping_sub(py);
                            if dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy))
                                < min_distance.wrapping_mul(min_distance)
                            {
                                valid = false;
                                break;
                            }
                        }
                    }
                    if valid {
                        points.push((x, y));
                    }
                }
                points_table(lua, &points)
            },
        )?,
    )?;

    geo.set(
        "poissonDiskSampling",
        lua.create_function(
            |lua,
             (
                SolInt(x1),
                SolInt(y1),
                SolInt(x2),
                SolInt(y2),
                min_distance,
                SolOptionalTable(options),
            ): (SolInt, SolInt, SolInt, SolInt, f32, SolOptionalTable)| {
                let mut seed = seed_now() as i32;
                let mut max_attempts = 30;
                if let Some(opts) = &options {
                    seed = get_or_sol_int(opts, "seed", seed);
                    max_attempts = get_or_sol_int(opts, "maxAttempts", 30);
                }
                let (min_x, max_x) = (x1.min(x2), x1.max(x2));
                let (min_y, max_y) = (y1.min(y2), y1.max(y2));
                let width = max_x.wrapping_sub(min_x) as f32;
                let height = max_y.wrapping_sub(min_y) as f32;
                let cell_size = min_distance / 2.0f32.sqrt();
                let grid_width = (width / cell_size).ceil() as i32;
                let grid_height = (height / cell_size).ceil() as i32;
                // The original divides by minDistance unchecked: a
                // non-positive/non-finite distance or an absurd grid makes
                // it allocate a gigantic grid or loop forever. Bail
                // out with an empty result instead of crashing.
                if min_distance <= 0.0
                    || !min_distance.is_finite()
                    || grid_width < 0
                    || grid_height < 0
                    || i64::from(grid_width) * i64::from(grid_height) > 50_000_000
                {
                    return lua.create_table();
                }
                let (grid_width, grid_height) = (grid_width as usize, grid_height as usize);
                let mut rng = Mt19937::new(seed as u32);
                let mut grid = vec![vec![-1i32; grid_width]; grid_height];
                let mut points: Vec<(f32, f32)> = Vec::new();
                let mut active_list: Vec<usize> = Vec::new();

                let first_x = rng.uniform_real(0.0, width);
                let first_y = rng.uniform_real(0.0, height);
                points.push((first_x, first_y));
                active_list.push(0);
                let gx = (first_x / cell_size) as i32;
                let gy = (first_y / cell_size) as i32;
                if gx >= 0 && (gx as usize) < grid_width && gy >= 0 && (gy as usize) < grid_height {
                    grid[gy as usize][gx as usize] = 0;
                }

                while !active_list.is_empty() {
                    // Raw engine draw modulo the active count, as in
                    // the original (not a uniform distribution).
                    let rand_index = (rng.next_u32() as usize) % active_list.len();
                    let point = points[active_list[rand_index]];
                    let mut found = false;
                    for _ in 0..max_attempts {
                        // The original's 3.14159265f literal rounds to
                        // the same f32 as PI.
                        let angle = rng.uniform_real(0.0, 1.0) * 2.0 * std::f32::consts::PI;
                        let r = min_distance + rng.uniform_real(0.0, 1.0) * min_distance;
                        let new_x = point.0 + r * angle.cos();
                        let new_y = point.1 + r * angle.sin();
                        if new_x < 0.0 || new_x >= width || new_y < 0.0 || new_y >= height {
                            continue;
                        }
                        let ngx = (new_x / cell_size) as i32;
                        let ngy = (new_y / cell_size) as i32;
                        let mut valid = true;
                        'neighbors: for dy in -2..=2 {
                            for dx in -2..=2 {
                                let (cx, cy) = (ngx + dx, ngy + dy);
                                if cx >= 0
                                    && (cx as usize) < grid_width
                                    && cy >= 0
                                    && (cy as usize) < grid_height
                                {
                                    let neighbor_idx = grid[cy as usize][cx as usize];
                                    if neighbor_idx >= 0 {
                                        let neighbor = points[neighbor_idx as usize];
                                        let ddx = new_x - neighbor.0;
                                        let ddy = new_y - neighbor.1;
                                        if ddx * ddx + ddy * ddy < min_distance * min_distance {
                                            valid = false;
                                            break 'neighbors;
                                        }
                                    }
                                }
                            }
                        }
                        if valid {
                            let new_idx = points.len();
                            points.push((new_x, new_y));
                            active_list.push(new_idx);
                            if ngx >= 0
                                && (ngx as usize) < grid_width
                                && ngy >= 0
                                && (ngy as usize) < grid_height
                            {
                                // One point per cell: later points
                                // overwrite, as in the original.
                                grid[ngy as usize][ngx as usize] = new_idx as i32;
                            }
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        active_list.remove(rand_index);
                    }
                }

                let truncated: Vec<(i32, i32)> = points
                    .iter()
                    .map(|&(x, y)| {
                        (
                            (x as i32).wrapping_add(min_x),
                            (y as i32).wrapping_add(min_y),
                        )
                    })
                    .collect();
                points_table(lua, &truncated)
            },
        )?,
    )?;

    lua.globals().set("geo", geo)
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
        function pts3(t)
            local parts = {}
            for i, p in ipairs(t) do parts[i] = p.x .. "," .. p.y .. "," .. p.z end
            return table.concat(parts, ";")
        end
        function gridstr(g)
            local rows = {}
            for i, row in ipairs(g) do rows[i] = table.concat(row, ",") end
            return table.concat(rows, "/")
        end
    "#;

    fn run(script: &str) {
        let lua = Lua::new();
        register_geo(&lua).unwrap();
        lua.load(format!("{PRELUDE}\n{script}"))
            .exec()
            .unwrap_or_else(|e| panic!("script failed: {e}\n{script}"));
    }

    #[test]
    fn lines() {
        run(r#"
            assert(pts(geo.bresenhamLine(0, 0, 3, 2)) == "0,0;1,1;2,1;3,2")
            -- Direction matters: the reverse line differs.
            assert(pts(geo.bresenhamLine(3, 2, 0, 0)) == "3,2;2,1;1,1;0,0")
            assert(pts(geo.bresenhamLine(2, 2, 2, 2)) == "2,2")
            assert(pts(geo.bresenhamLine(1, 3, 1, 0)) == "1,3;1,2;1,1;1,0")
            assert(pts3(geo.bresenhamLine3d(0, 0, 0, 2, 1, 0)) == "0,0,0;1,0,0;2,1,0")
            assert(pts3(geo.bresenhamLine3d(5, 5, 5, 5, 5, 5)) == "5,5,5")
            assert(pts3(geo.bresenhamLine3d(0, 0, 2, 0, 0, 0)) == "0,0,2;0,0,1;0,0,0")
        "#);
    }

    #[test]
    fn bezier() {
        run(r#"
            assert(pts(geo.bezierCurve({{x=0,y=0},{x=10,y=10},{x=20,y=0}}, 2))
                == "0.0,0.0;10.0,5.0;20.0,0.0")
            assert(pts(geo.bezierCurve({{0,0},{10,20}}, 2)) == "0.0,0.0;5.0,10.0;10.0,20.0")
            assert(#geo.bezierCurve({{x=0,y=0},{x=1,y=1}}) == 21)
            assert(#geo.bezierCurve({{x=0,y=0}}) == 0)
            assert(#geo.bezierCurve({{x=0,y=0},{x=1,y=1}}, -1) == 0)
            local nan = geo.bezierCurve({{x=0,y=0},{x=1,y=1}}, 0)
            assert(#nan == 1 and nan[1].x ~= nan[1].x)
            assert(pts3(geo.bezierCurve3d({{x=0,y=0,z=0},{x=10,y=20,z=30}}, 2))
                == "0.0,0.0,0.0;5.0,10.0,15.0;10.0,20.0,30.0")
            -- No array fallback in 3D: array points read as origin.
            assert(pts3(geo.bezierCurve3d({{1,2,3},{4,5,6}}, 1)) == "0.0,0.0,0.0;0.0,0.0,0.0")
        "#);
    }

    #[test]
    fn flood_fill() {
        run(r#"
            local g = {{1,1,0},{1,0,0},{0,0,1}}
            assert(gridstr(geo.floodFill(g, 1, 1, 9)) == "9,9,0/9,0,0/0,0,1")
            assert(gridstr(g) == "1,1,0/1,0,0/0,0,1", "input untouched")
            local diag = {{1,0},{0,1}}
            assert(gridstr(geo.floodFill(diag, 1, 1, 5)) == "5,0/0,1")
            assert(gridstr(geo.floodFill(diag, 1, 1, 5, {eightConnected=true})) == "5,0/0,5")
            -- Early returns hand back the input table itself.
            assert(rawequal(geo.floodFill(g, 0, 1, 9), g))
            assert(rawequal(geo.floodFill(g, 4, 1, 9), g))
            assert(rawequal(geo.floodFill(g, 1, 1, 1), g))
            local empty = {}
            assert(rawequal(geo.floodFill(empty, 1, 1, 9), empty))
            -- BFS order: up, right, down, left.
            assert(pts(geo.getFloodFillPositions({{1,1},{1,1}}, 1, 1))
                == "1,1;2,1;1,2;2,2")
            assert(#geo.getFloodFillPositions(g, 9, 9) == 0)
            assert(pts(geo.getFloodFillPositions(diag, 1, 1, {eightConnected=true}))
                == "1,1;2,2")
        "#);
    }

    #[test]
    fn shapes() {
        run(r#"
            assert(pts(geo.circle(0, 0, 1, {filled=true})) == "0,-1;-1,0;0,0;1,0;0,1")
            assert(pts(geo.circle(3, 4, 0, {filled=true})) == "3,4")
            assert(#geo.circle(0, 0, -1, {filled=true}) == 0)
            -- Outline emits all 8 octants, duplicates included.
            assert(pts(geo.circle(0, 0, 0)) == "0,0;0,0;0,0;0,0;0,0;0,0;0,0;0,0")
            assert(pts(geo.circle(0, 0, 1)) ==
                "1,0;0,1;0,1;-1,0;-1,0;0,-1;0,-1;1,0;" ..
                "1,1;1,1;-1,1;-1,1;-1,-1;-1,-1;1,-1;1,-1")
            assert(#geo.circle(0, 0, -1) == 0)
            assert(pts(geo.ellipse(0, 0, 2, 1, {filled=true}))
                == "0,-1;-2,0;-1,0;0,0;1,0;2,0;0,1")
            assert(#geo.ellipse(0, 0, 0, 1, {filled=true}) == 0)
            assert(pts(geo.ellipse(0, 0, 1, 1)) == "0,1;0,1;0,-1;0,-1;1,0;-1,0;1,0;-1,0")
            assert(pts(geo.ellipse(0, 0, 0, 0)) == "0,0;0,0;0,0;0,0")
            assert(pts(geo.rectangle(2, 2, 0, 1)) == "0,1;0,2;1,1;1,2;2,1;2,2")
            assert(pts(geo.rectangle(0, 0, 2, 1, {filled=true}))
                == "0,0;1,0;2,0;0,1;1,1;2,1")
            assert(pts(geo.rectangle(1, 1, 1, 1)) == "1,1;1,1")
            assert(pts(geo.polygon({{x=0,y=0},{x=2,y=0},{x=0,y=2}}))
                == "0,0;1,0;2,0;2,0;1,1;0,2;0,2;0,1;0,0")
            assert(#geo.polygon({{x=0,y=0},{x=1,y=1}}) == 0)
        "#);
    }

    #[test]
    fn distances_and_containment() {
        run(r#"
            assert(geo.distance(0, 0, 3, 4) == 5.0)
            assert(math.type(geo.distance(0, 0, 3, 4)) == "float")
            assert(geo.distanceSq(0, 0, 3, 4) == 25.0)
            assert(geo.distanceManhattan(0, 0, 3, -4) == 7)
            assert(math.type(geo.distanceManhattan(0, 0, 3, 4)) == "integer")
            assert(geo.distanceChebyshev(0, 0, 3, -4) == 4)
            -- int arguments truncate toward zero.
            assert(geo.distanceManhattan(0.9, 0, 2.9, 0) == 2)
            assert(geo.pointInCircle(3, 4, 0, 0, 5))
            assert(not geo.pointInCircle(3, 4, 0, 0, 4.9))
            assert(geo.pointInRectangle(1, 1, 2, 2, 0, 0))
            assert(not geo.pointInRectangle(3, 1, 2, 2, 0, 0))
            local square = {{x=0,y=0},{x=10,y=0},{x=10,y=10},{x=0,y=10}}
            assert(geo.pointInPolygon(5, 5, square))
            assert(not geo.pointInPolygon(15, 5, square))
            assert(geo.pointInPolygon(5, 5, {{0,0},{10,0},{10,10},{0,10}}))
            assert(not geo.pointInPolygon(5, 5, {{x=0,y=0},{x=1,y=1}}))
        "#);
    }

    #[test]
    fn random_scatter_seeded() {
        // Expected points from the g++ reference program.
        run(r#"
            assert(pts(geo.randomScatter(0, 0, 20, 20, 8, {seed=7, minDistance=5}))
                == "1,4;16,6;9,20;11,5;5,0;10,11;14,18;1,14")
            -- Inverted bounds normalize to the same distributions.
            assert(pts(geo.randomScatter(20, 20, 0, 0, 8, {seed=7, minDistance=5}))
                == "1,4;16,6;9,20;11,5;5,0;10,11;14,18;1,14")
            assert(#geo.randomScatter(0, 0, 10, 10, 0, {seed=1}) == 0)
            assert(#geo.randomScatter(0, 0, 10, 10, -3, {seed=1}) == 0)
            -- Impossible minDistance stops after count*100 attempts.
            local few = geo.randomScatter(0, 0, 1, 1, 10, {seed=1, minDistance=100})
            assert(#few == 1)
        "#);
    }

    #[test]
    fn poisson_seeded() {
        // Expected points from the g++ reference program.
        run(r#"
            assert(pts(geo.poissonDiskSampling(0, 0, 30, 20, 6, {seed=3}))
                == "16,1;23,7;29,2;29,8;25,14;7,4;9,12;16,9;23,0;18,17;1,15;0,7;1,0;12,18")
            -- Zero width still yields the initial point.
            local one = geo.poissonDiskSampling(5, 5, 5, 10, 2, {seed=1})
            assert(#one == 1 and one[1].x == 5)
            assert(#geo.poissonDiskSampling(0, 0, 10, 10, 5, {seed=1, maxAttempts=0}) == 1)
            assert(#geo.poissonDiskSampling(0, 0, 10, 10, 0, {seed=1}) == 0)
            assert(#geo.poissonDiskSampling(0, 0, 10, 10, -1, {seed=1}) == 0)
        "#);
    }

    #[test]
    fn sol_conversion_semantics() {
        run(r#"
            -- sol::optional<...>: a wrongly-typed steps/options
            -- argument is absent, not an error.
            assert(#geo.bezierCurve({{x=0,y=0},{x=1,y=1}}, "x") == 21)
            assert(#geo.bezierCurve({{x=0,y=0},{x=1,y=1}}, true) == 21)
            assert(#geo.bezierCurve3d({{x=0,y=0,z=0},{x=1,y=1,z=1}}, {}) == 21)
            assert(#geo.bezierCurve({{x=0,y=0},{x=1,y=1}}, "2") == 3)
            assert(#geo.bezierCurve({{x=0,y=0},{x=1,y=1}}, 2.9) == 3)
            assert(#geo.circle(0, 0, 1, "x") == 16)
            assert(#geo.circle(0, 0, 1, true) == 16)
            assert(gridstr(geo.floodFill({{1,0},{0,1}}, 1, 1, 5, "x")) == "5,0/0,1")
            assert(#geo.polygon({{x=0,y=0},{x=2,y=0},{x=0,y=2}}, "x") == 9)
            assert(#geo.randomScatter(0, 0, 10, 10, 3, "x") == 3)
            -- sol2 int conversion wraps out-of-range numbers
            -- through a 64-bit integer instead of raising.
            assert(geo.distanceManhattan(0, 0, 3000000000.0, 0) == 1294967296)
            assert(geo.distanceChebyshev(0, 0, 4294967296.0, 5) == 5)
            assert(#geo.randomScatter(0, 0, 10, 10, 4294967296.0, {seed=1}) == 0)
            assert(pts(geo.randomScatter(0, 0, 20, 20, 8, {seed=4294967303.0, minDistance=5}))
                == "1,4;16,6;9,20;11,5;5,0;10,11;14,18;1,14")
            assert(pts(geo.polygon({{x=4294967298.0,y=0},{x=0,y=0},{x=0,y=2}}))
                == pts(geo.polygon({{x=2,y=0},{x=0,y=0},{x=0,y=2}})))
            assert(gridstr(geo.floodFill({{3000000000.0,5}}, 2, 1, 9))
                == "-1294967296,9")
            assert(not pcall(geo.floodFill, {{true,5}}, 1, 1, 9))
            assert(not pcall(geo.bresenhamLine, true, 0, 1, 1))
            -- get_or booleans go through lua_toboolean.
            assert(#geo.circle(0, 0, 1, {filled=1}) == 5)
            assert(gridstr(geo.floodFill({{1,0},{0,1}}, 1, 1, 5, {eightConnected=1}))
                == "5,0/0,5")
            -- Degenerate shapes keep the original's duplicates and
            -- empty results.
            assert(pts(geo.rectangle(1, 1, 1, 3)) == "1,1;1,3;1,2;1,2")
            assert(#geo.ellipse(0, 0, 2, -1) == 0)
            assert(pts(geo.ellipse(0, 0, -2, 1)) == pts(geo.ellipse(0, 0, 2, 1)))
            assert(#geo.poissonDiskSampling(0, 0, 10, 10, 1/0, {seed=1}) == 0)
            assert(#geo.poissonDiskSampling(0, 0, 10, 10, 0/0, {seed=1}) == 0)
        "#);
    }
}
