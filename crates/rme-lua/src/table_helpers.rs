//! Shared Lua-table plumbing for the `geo` / `algo` ports
//! (`lua_api_geo.cpp`, `lua_api_algo.cpp`): sol2 `get_or` point
//! parsing, grid <-> table conversion and result-table builders.
//!
//! Conversion notes: sol2 and mlua both truncate Lua floats toward
//! zero for `int` targets and accept numeric strings. Where they
//! differ is error text on non-convertible values (sol2 throws its
//! own `sol::error`, mlua raises a conversion error); both abort the
//! call, so scripts see an error either way, just worded differently.

use mlua::{FromLua, Lua, Result, Table, Value};

/// sol2 `int` conversion (`stack::check`/`get` over
/// `lua_isnumber`/`lua_tointeger`): integers wrap to 32 bits,
/// floats truncate toward zero through a 64-bit integer (a value
/// that does not fit one reads as 0, as `lua_tointeger` fails),
/// and numeric strings convert. Anything else does not match an
/// `int` parameter at all.
pub(crate) fn sol_int(value: &Value) -> Option<i32> {
    let from_float = |v: f64| {
        if v.is_finite() && v > -9_223_372_036_854_775_808.0 && v < 9_223_372_036_854_775_808.0 {
            (v as i64) as i32
        } else {
            0
        }
    };
    match value {
        Value::Integer(v) => Some(*v as i32),
        Value::Number(v) => Some(from_float(*v)),
        Value::String(s) => {
            let text = s.to_str().ok()?;
            let text = text.trim();
            if let Ok(v) = text.parse::<i64>() {
                Some(v as i32)
            } else if let Ok(v) = text.parse::<f64>() {
                Some(from_float(v))
            } else {
                // Lua also reads hexadecimal numerals.
                let (sign, digits) = match text.strip_prefix('-') {
                    Some(rest) => (-1i64, rest),
                    None => (1, text.strip_prefix('+').unwrap_or(text)),
                };
                i64::from_str_radix(digits.strip_prefix("0x")?, 16)
                    .ok()
                    .map(|v| (sign * v) as i32)
            }
        }
        _ => None,
    }
}

/// A required sol2 `int` argument. mlua's own `i32` conversion
/// rejects out-of-range numbers where sol2 wraps them, so geo/algo
/// signatures take this instead.
#[derive(Clone, Copy)]
pub(crate) struct SolInt(pub i32);

impl FromLua for SolInt {
    fn from_lua(value: Value, _lua: &Lua) -> Result<Self> {
        sol_int(&value)
            .map(SolInt)
            .ok_or_else(|| mlua::Error::FromLuaConversionError {
                from: value.type_name(),
                to: "i32".to_string(),
                message: Some("expected number or string coercible to number".to_string()),
            })
    }
}

/// sol2 `sol::optional<int>`: a missing, nil or non-numeric
/// argument is simply absent, never an error.
#[derive(Clone, Copy)]
pub(crate) struct SolOptionalInt(pub Option<i32>);

impl FromLua for SolOptionalInt {
    fn from_lua(value: Value, _lua: &Lua) -> Result<Self> {
        Ok(SolOptionalInt(sol_int(&value)))
    }
}

/// sol2 `sol::optional<sol::table>`: a missing, nil or non-table
/// argument is simply absent, never an error.
pub(crate) struct SolOptionalTable(pub Option<Table>);

impl FromLua for SolOptionalTable {
    fn from_lua(value: Value, _lua: &Lua) -> Result<Self> {
        Ok(SolOptionalTable(match value {
            Value::Table(table) => Some(table),
            _ => None,
        }))
    }
}

/// sol2 `sol::optional<float>`: a missing, nil or non-numeric
/// argument is simply absent, never an error; numeric strings
/// convert like `lua_isnumber`.
#[derive(Clone, Copy)]
pub(crate) struct SolOptionalFloat(pub Option<f32>);

impl FromLua for SolOptionalFloat {
    fn from_lua(value: Value, lua: &Lua) -> Result<Self> {
        Ok(SolOptionalFloat(f32::from_lua(value, lua).ok()))
    }
}

/// sol2 `sol::optional<std::string>`: strings pass through and
/// numbers convert through `lua_tolstring` (`lua_isstring`
/// accepts them); anything else is absent. Non-UTF-8 bytes are
/// lossy-decoded, which cannot match any ASCII name the callers
/// resolve against, exactly like the original byte comparison.
pub(crate) struct SolOptionalString(pub Option<String>);

impl FromLua for SolOptionalString {
    fn from_lua(value: Value, lua: &Lua) -> Result<Self> {
        Ok(SolOptionalString(
            mlua::String::from_lua(value, lua)
                .ok()
                .map(|text| text.to_string_lossy()),
        ))
    }
}

/// Lua `lua_tostring` spelling of a float (`%.14g`, plus a
/// trailing `.0` when the result would look like an integer).
pub(crate) fn lua_float_string(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_owned();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.to_owned();
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0".to_owned()
        } else {
            "0.0".to_owned()
        };
    }
    // 14 significant digits, then %g's fixed/scientific choice.
    let scientific = format!("{value:.13e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("scientific format");
    let exponent: i32 = exponent.parse().expect("exponent");
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let digits: String = mantissa
        .trim_start_matches('-')
        .chars()
        .filter(|c| *c != '.')
        .collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let body = if (-4..14).contains(&exponent) {
        if exponent >= 0 {
            let split = exponent as usize + 1;
            if digits.len() > split {
                format!("{}.{}.0", &digits[..split], &digits[split..])
                    .trim_end_matches(".0")
                    .to_owned()
            } else {
                format!("{digits}{}.0", "0".repeat(split - digits.len()))
            }
        } else {
            format!("0.{}{digits}", "0".repeat((-exponent - 1) as usize))
        }
    } else {
        let mantissa = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits.to_owned()
        };
        format!(
            "{mantissa}e{}{:02}",
            if exponent < 0 { "-" } else { "+" },
            exponent.abs()
        )
    };
    format!("{sign}{body}")
}

/// sol2 `table::get_or(key, default)` for an `int` value, with the
/// wrapping conversion above (mlua's `i32` would reject an
/// out-of-range number and fall back to the default).
pub(crate) fn get_or_sol_int(table: &Table, key: &str, default: i32) -> i32 {
    table
        .get::<Value>(key)
        .ok()
        .and_then(|value| sol_int(&value))
        .unwrap_or(default)
}

/// sol2 `table::get_or(key, default)`: the default when the key is
/// missing or not convertible to the requested type.
pub(crate) fn get_or<K, T>(table: &Table, key: K, default: T) -> T
where
    K: mlua::IntoLua,
    T: FromLua,
{
    table
        .get::<Option<T>>(key)
        .ok()
        .flatten()
        .unwrap_or(default)
}

/// `{x = x, y = y}` point table, the shape every geo/algo point
/// list uses.
pub(crate) fn point_table(lua: &Lua, x: i32, y: i32) -> Result<Table> {
    let point = lua.create_table()?;
    point.set("x", x)?;
    point.set("y", y)?;
    Ok(point)
}

pub(crate) fn point3_table(lua: &Lua, x: i32, y: i32, z: i32) -> Result<Table> {
    let point = lua.create_table()?;
    point.set("x", x)?;
    point.set("y", y)?;
    point.set("z", z)?;
    Ok(point)
}

/// 1-based array of `{x=, y=}` points.
pub(crate) fn points_table(lua: &Lua, points: &[(i32, i32)]) -> Result<Table> {
    let result = lua.create_table()?;
    for (i, &(x, y)) in points.iter().enumerate() {
        result.set(i + 1, point_table(lua, x, y)?)?;
    }
    Ok(result)
}

/// Iterate a Lua table's values in `lua_next` order, keeping only
/// sub-tables. sol2's `for (auto &kv : table)` walks the same
/// `lua_next` order, so array entries come out in index order and
/// hash entries in Lua's (unspecified) hash order in both.
fn sub_tables(table: &Table) -> Result<Vec<Table>> {
    let mut out = Vec::new();
    for pair in table.clone().pairs::<Value, Value>() {
        if let (_, Value::Table(pt)) = pair? {
            out.push(pt);
        }
    }
    Ok(out)
}

/// Parse `{x=, y=}` / `{x, y}` float points. With `array_fallback`,
/// a missing/non-convertible `x` falls back to `[1]` (then 0), as in
/// `bezierCurve` / `pointInPolygon`; without it only the named
/// fields count.
pub(crate) fn parse_points_f32(table: &Table, array_fallback: bool) -> Result<Vec<(f32, f32)>> {
    let mut points = Vec::new();
    for pt in sub_tables(table)? {
        let (x, y) = if array_fallback {
            (
                get_or(&pt, "x", get_or(&pt, 1, 0.0f32)),
                get_or(&pt, "y", get_or(&pt, 2, 0.0f32)),
            )
        } else {
            (get_or(&pt, "x", 0.0f32), get_or(&pt, "y", 0.0f32))
        };
        points.push((x, y));
    }
    Ok(points)
}

/// Parse `{x=, y=, z=}` float points (`bezierCurve3d` has no array
/// fallback in the original).
pub(crate) fn parse_points3_f32(table: &Table) -> Result<Vec<(f32, f32, f32)>> {
    let mut points = Vec::new();
    for pt in sub_tables(table)? {
        points.push((
            get_or(&pt, "x", 0.0f32),
            get_or(&pt, "y", 0.0f32),
            get_or(&pt, "z", 0.0f32),
        ));
    }
    Ok(points)
}

/// Parse `{x=, y=}` / `{x, y}` integer points (`polygon`, `voronoi`).
pub(crate) fn parse_points_i32(table: &Table) -> Result<Vec<(i32, i32)>> {
    let mut points = Vec::new();
    for pt in sub_tables(table)? {
        let coord = |name: &str, index: i32| {
            pt.get::<Value>(name)
                .ok()
                .and_then(|value| sol_int(&value))
                .unwrap_or_else(|| {
                    pt.get::<Value>(index)
                        .ok()
                        .and_then(|value| sol_int(&value))
                        .unwrap_or(0)
                })
        };
        points.push((coord("x", 1), coord("y", 2)));
    }
    Ok(points)
}

/// Grid dimensions the `geo` way (`floodFill`): height is the
/// table's raw length, width the first row's raw length when row 1
/// is a table, else 0.
pub(crate) fn grid_dimensions_geo(table: &Table) -> Result<(i32, i32)> {
    let height = table.raw_len() as i32;
    let width = match table.get::<Value>(1)? {
        Value::Table(first_row) => first_row.raw_len() as i32,
        _ => 0,
    };
    Ok((width, height))
}

/// Grid dimensions the `algo` way: both stay 0 unless row 1 exists
/// (non-nil), and width stays 0 unless row 1 is a table.
pub(crate) fn grid_dimensions_algo(table: &Table) -> Result<(i32, i32)> {
    let (mut width, mut height) = (0, 0);
    match table.get::<Value>(1)? {
        Value::Nil => {}
        Value::Table(first_row) => {
            height = table.raw_len() as i32;
            width = first_row.raw_len() as i32;
        }
        _ => {
            height = table.raw_len() as i32;
        }
    }
    Ok((width, height))
}

/// `tableToGrid` from `lua_api_algo.cpp` (also the conversion
/// `floodFill` inlines): missing rows/cells read as 0, present
/// non-convertible cells raise, as sol2's `get<int>` does.
pub(crate) fn table_to_grid(table: &Table, width: i32, height: i32) -> Result<Vec<Vec<i32>>> {
    let mut grid = vec![vec![0i32; width.max(0) as usize]; height.max(0) as usize];
    for y in 1..=height {
        if let Value::Table(row) = table.get::<Value>(y)? {
            for x in 1..=width {
                match row.get::<Value>(x)? {
                    Value::Nil => {}
                    value => {
                        grid[(y - 1) as usize][(x - 1) as usize] =
                            sol_int(&value).ok_or_else(|| mlua::Error::FromLuaConversionError {
                                from: value.type_name(),
                                to: "i32".to_string(),
                                message: Some(
                                    "expected number or string coercible to number".to_string(),
                                ),
                            })?;
                    }
                }
            }
        }
    }
    Ok(grid)
}

/// `tableToFloatGrid` from `lua_api_algo.cpp`.
pub(crate) fn table_to_float_grid(table: &Table, width: i32, height: i32) -> Result<Vec<Vec<f32>>> {
    let mut grid = vec![vec![0.0f32; width.max(0) as usize]; height.max(0) as usize];
    for y in 1..=height {
        if let Value::Table(row) = table.get::<Value>(y)? {
            for x in 1..=width {
                if let Some(value) = row.get::<Option<f32>>(x)? {
                    grid[(y - 1) as usize][(x - 1) as usize] = value;
                }
            }
        }
    }
    Ok(grid)
}

/// `gridToTable`: 1-based rows of integers.
pub(crate) fn grid_to_table(lua: &Lua, grid: &[Vec<i32>]) -> Result<Table> {
    let result = lua.create_table()?;
    for (y, row) in grid.iter().enumerate() {
        let lua_row = lua.create_table()?;
        for (x, &value) in row.iter().enumerate() {
            lua_row.set(x + 1, value)?;
        }
        result.set(y + 1, lua_row)?;
    }
    Ok(result)
}

/// `floatGridToTable`: 1-based rows of floats (Lua float subtype,
/// even for integral values, as sol2 pushes `float`).
pub(crate) fn float_grid_to_table(lua: &Lua, grid: &[Vec<f32>]) -> Result<Table> {
    let result = lua.create_table()?;
    for (y, row) in grid.iter().enumerate() {
        let lua_row = lua.create_table()?;
        for (x, &value) in row.iter().enumerate() {
            lua_row.set(x + 1, value)?;
        }
        result.set(y + 1, lua_row)?;
    }
    Ok(result)
}

/// sol2 `new_usertype` tables carry every registered member as an
/// unbound function: `Tile.select(tile)` is `tile:select()`, and a
/// property entry gets with no extra argument and sets with one
/// (`Item.count(item)`, `Item.count(item, 5)`). mlua userdata has
/// no such table, so the handle-type globals are filled with
/// dispatch wrappers over the instance's own member lookup; the
/// member lists come from the original `new_usertype` calls
/// (`sol::property` entries are properties, the rest methods —
/// the distinction matters for function-valued properties like
/// `Map.tiles`, which must be returned, not called).
pub(crate) fn set_usertype_members(
    lua: &Lua,
    table: &Table,
    properties: &[&str],
    methods: &[&str],
) -> Result<()> {
    let factory: mlua::Function = lua
        .load(
            "return function(name, is_method)\n\
             return function(self, ...)\n\
             if is_method then return self[name](self, ...) end\n\
             if select('#', ...) > 0 then self[name] = (...) return end\n\
             return self[name]\n\
             end\n\
             end",
        )
        .eval()?;
    for name in properties {
        table.set(*name, factory.call::<mlua::Function>((*name, false))?)?;
    }
    for name in methods {
        table.set(*name, factory.call::<mlua::Function>((*name, true))?)?;
    }
    Ok(())
}
