//! Ports of the standalone Lua API registrations:
//! `lua_api_position.cpp` (`Position` usertype),
//! `lua_api_color.cpp` (`Color` table), `lua_api_json.cpp`
//! (`json` table) and `lua_api_noise.cpp` (`noise` table over the
//! FastNoiseLite port in `fast_noise`). The `algo`/`geo` tables
//! live in their own modules; the remaining `lua_api_*` modules
//! need editor/map state and land with the script manager's
//! context in later chunks.

use mlua::{
    AnyUserData, Lua, MetaMethod, MultiValue, Result, Table, UserData, UserDataFields,
    UserDataMethods, Value,
};
use rme_core::Position;

/// Lua-facing wrapper so `rme_core::Position` stays GUI/Lua-free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LuaPosition(pub Position);

impl UserData for LuaPosition {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("x", |_, this| Ok(this.0.x));
        fields.add_field_method_set("x", |_, this, value: i32| {
            this.0.x = value;
            Ok(())
        });
        fields.add_field_method_get("y", |_, this| Ok(this.0.y));
        fields.add_field_method_set("y", |_, this, value: i32| {
            this.0.y = value;
            Ok(())
        });
        fields.add_field_method_get("z", |_, this| Ok(this.0.z));
        fields.add_field_method_set("z", |_, this, value: i32| {
            this.0.z = value;
            Ok(())
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("isValid", |_, this, ()| Ok(this.0.is_valid()));
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaPosition>()
                .is_ok_and(|other| this.0 == other.0))
        });
        methods.add_meta_method(MetaMethod::Add, |_, this, other: AnyUserData| {
            Ok(LuaPosition(this.0 + other.borrow::<LuaPosition>()?.0))
        });
        methods.add_meta_method(MetaMethod::Sub, |_, this, other: AnyUserData| {
            Ok(LuaPosition(this.0 - other.borrow::<LuaPosition>()?.0))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!(
                "Position({}, {}, {})",
                this.0.x, this.0.y, this.0.z
            ))
        });
    }
}

/// `LuaAPI::registerPosition`: `Position()`, `Position(x, y, z)` and
/// `Position{x=, y=, z=}` (missing table fields default to 0), with
/// sol2's `Position.new(...)` alias.
pub fn register_position(lua: &Lua) -> Result<()> {
    fn make_position(args: MultiValue) -> Result<LuaPosition> {
        // sol2 overloads: `Position()`, `Position(int, int, int)`
        // and the table factory. One or two numeric arguments (or
        // nil) match no overload and error, as in the original.
        let mut values = args.into_iter();
        let position = match values.next() {
            None => Position::new(0, 0, 0),
            Some(Value::Table(table)) => Position::new(
                get_or_int(&table, "x")? as i32,
                get_or_int(&table, "y")? as i32,
                get_or_int(&table, "z")? as i32,
            ),
            Some(first) => {
                let x = i32::from_lua(first)?;
                let (Some(y), Some(z)) = (values.next(), values.next()) else {
                    return Err(mlua::Error::RuntimeError(
                        "Position expects (), (x, y, z) or {x=, y=, z=}".to_owned(),
                    ));
                };
                Position::new(x, i32::from_lua(y)?, i32::from_lua(z)?)
            }
        };
        Ok(LuaPosition(position))
    }
    let constructor = lua.create_function(|_, args: MultiValue| make_position(args))?;
    // sol2 usertypes are tables with a call metamethod and `.new`;
    // mirror that shape so both `Position(...)` and
    // `Position.new(...)` work. `__call` receives the table itself
    // as its first argument, which is dropped.
    let table = lua.create_table()?;
    table.set("new", constructor)?;
    // sol2 usertype members as unbound functions (`Position.x(p)`,
    // `Position.isValid(p)`); x/y/z are member variables.
    crate::table_helpers::set_usertype_members(lua, &table, &["x", "y", "z"], &["isValid"])?;
    let metatable = lua.create_table()?;
    metatable.set(
        "__call",
        lua.create_function(|_, args: MultiValue| {
            make_position(args.into_iter().skip(1).collect())
        })?,
    )?;
    table.set_metatable(Some(metatable));
    lua.globals().set("Position", table)
}

trait FromLuaValue: Sized {
    fn from_lua(value: Value) -> Result<Self>;
}
impl FromLuaValue for i32 {
    fn from_lua(value: Value) -> Result<Self> {
        match value {
            Value::Integer(i) => Ok(i as i32),
            Value::Number(n) => Ok(n as i32),
            other => Err(mlua::Error::FromLuaConversionError {
                from: other.type_name(),
                to: "i32".to_owned(),
                message: None,
            }),
        }
    }
}

/// sol2 `table.get_or(key, 0)`: a missing/nil field defaults to
/// 0, a present non-number errors instead of defaulting.
fn get_or_int(table: &Table, key: &str) -> Result<i64> {
    match table.get::<Value>(key)? {
        Value::Nil => Ok(0),
        Value::Integer(i) => Ok(i),
        Value::Number(n) => Ok(n as i64),
        other => Err(mlua::Error::FromLuaConversionError {
            from: other.type_name(),
            to: "i64".to_owned(),
            message: None,
        }),
    }
}

fn color_table(lua: &Lua, r: i64, g: i64, b: i64) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("r", r)?;
    table.set("g", g)?;
    table.set("b", b)?;
    Ok(table)
}

/// `std::stoul(h, nullptr, 16)` as used by `Color.hex`: leading
/// whitespace/sign allowed, parses a hex prefix, 0 on no digits or
/// out of range.
fn stoul_hex(text: &str) -> u64 {
    let text = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = text.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    if digits.is_empty() {
        return 0;
    }
    match u64::from_str_radix(&digits, 16) {
        Ok(value) if negative => value.wrapping_neg(),
        Ok(value) => value,
        Err(_) => 0,
    }
}

/// wxColour::ChangeLightness(percent): HSL lightness multiplied by
/// percent/100, clamped to 1. Channels wrap through unsigned char
/// on construction, as in the original's int -> wxColour conversion.
fn change_lightness(r: i64, g: i64, b: i64, percent: i64) -> (i64, i64, i64) {
    let (r, g, b) = (
        (r as u8) as f64 / 255.0,
        (g as u8) as f64 / 255.0,
        (b as u8) as f64 / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let mut lightness = (max + min) / 2.0;
    let (hue, saturation) = if (max - min).abs() < f64::EPSILON {
        (0.0, 0.0)
    } else {
        let delta = max - min;
        let saturation = if lightness > 0.5 {
            delta / (2.0 - max - min)
        } else {
            delta / (max + min)
        };
        let hue = if max == r {
            let mut h = (g - b) / delta;
            if g < b {
                h += 6.0;
            }
            h
        } else if max == g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        (hue / 6.0, saturation)
    };
    lightness = (lightness * percent as f64 / 100.0).min(1.0);
    let (r, g, b) = hsl_to_rgb(hue, saturation, lightness);
    (
        (r * 255.0).round() as i64,
        (g * 255.0).round() as i64,
        (b * 255.0).round() as i64,
    )
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0))
}

/// `LuaAPI::registerColor`.
pub fn register_color(lua: &Lua) -> Result<()> {
    let color = lua.create_table()?;
    color.set(
        "rgb",
        lua.create_function(|lua, (r, g, b): (i64, i64, i64)| color_table(lua, r, g, b))?,
    )?;
    color.set(
        "hex",
        lua.create_function(|lua, hex: String| {
            let mut h = hex.strip_prefix('#').unwrap_or(&hex).to_owned();
            if h.len() == 3 {
                let bytes = h.as_bytes();
                h = [bytes[0], bytes[0], bytes[1], bytes[1], bytes[2], bytes[2]]
                    .iter()
                    .map(|b| *b as char)
                    .collect();
            }
            let value = stoul_hex(&h);
            color_table(
                lua,
                ((value >> 16) & 0xFF) as i64,
                ((value >> 8) & 0xFF) as i64,
                (value & 0xFF) as i64,
            )
        })?,
    )?;
    for (name, sign) in [("lighten", 1i64), ("darken", -1i64)] {
        color.set(
            name,
            lua.create_function(move |lua, (table, percent): (Table, i64)| {
                let (r, g, b) = change_lightness(
                    get_or_int(&table, "r")?,
                    get_or_int(&table, "g")?,
                    get_or_int(&table, "b")?,
                    100 + sign * percent,
                );
                color_table(lua, r, g, b)
            })?,
        )?;
    }
    for (name, (r, g, b)) in [
        ("white", (255, 255, 255)),
        ("black", (0, 0, 0)),
        ("blue", (49, 130, 206)),
        ("red", (220, 53, 69)),
        ("green", (40, 167, 69)),
        ("yellow", (255, 193, 7)),
        ("orange", (253, 126, 20)),
        ("gray", (128, 128, 128)),
        ("lightGray", (245, 247, 250)),
        ("darkGray", (45, 55, 72)),
    ] {
        color.set(name, color_table(lua, r, g, b)?)?;
    }
    lua.globals().set("Color", color)
}

/// Depth cap for `luaToValue` recursion. The original recurses
/// unbounded (a cyclic table overflows the C++ stack); returning
/// null past the cap keeps a bad script from crashing the editor.
const JSON_MAX_DEPTH: usize = 512;

/// Depth cap for the decode parser. nlohmann recurses unbounded
/// (serde_json's 128-level limit made moderately nested input
/// decode to nil where the original succeeds); past the cap the
/// input is a parse error instead of a stack overflow.
const JSON_DECODE_MAX_DEPTH: usize = 1024;

/// `luaToValue` from `lua_api_json.cpp`. Numbers go through
/// `double` first, as in the original (`obj.as<double>()`, integral
/// values become int64), so Lua integers past 2^53 lose precision
/// exactly like sol2/nlohmann. Unsupported types become null.
fn lua_to_json(value: &Value, depth: usize) -> Result<serde_json::Value> {
    use serde_json::Value as Json;
    Ok(match value {
        Value::Nil => Json::Null,
        Value::Boolean(b) => Json::Bool(*b),
        Value::Integer(i) => number_to_json(*i as f64),
        Value::Number(n) => number_to_json(*n),
        Value::String(s) => Json::String(s.to_str()?.to_owned()),
        Value::Table(table) => {
            if depth >= JSON_MAX_DEPTH {
                return Ok(Json::Null);
            }
            let pairs: Vec<(Value, Value)> = table
                .clone()
                .pairs::<Value, Value>()
                .collect::<Result<_>>()?;
            // Array iff every key is an integer >= 1 and the keys
            // are dense (max key == count); the empty table is an
            // object, as in the original.
            let mut max_key = 0usize;
            let mut is_array = !pairs.is_empty();
            for (key, _) in &pairs {
                match key_as_array_index(key) {
                    Some(idx) => max_key = max_key.max(idx),
                    None => {
                        is_array = false;
                        break;
                    }
                }
            }
            if is_array && max_key != pairs.len() {
                is_array = false;
            }
            if is_array {
                let mut items = vec![Json::Null; pairs.len()];
                for (key, item) in &pairs {
                    let idx = key_as_array_index(key).expect("array key checked");
                    items[idx - 1] = lua_to_json(item, depth + 1)?;
                }
                Json::Array(items)
            } else {
                // nlohmann's default object is a std::map, so keys
                // dump sorted; serde_json's Map (without
                // preserve_order) is a BTreeMap and matches.
                let mut object = serde_json::Map::new();
                for (key, item) in &pairs {
                    let key = match key {
                        Value::String(s) => s.to_str()?.to_owned(),
                        Value::Integer(i) => i.to_string(),
                        // std::to_string(pair.first.as<int64_t>()):
                        // truncates float keys; the conversion is UB out of
                        // range; x86-64 cvttsd2si yields i64::MIN
                        // there (and for infinity), where a Rust
                        // cast would saturate to i64::MAX.
                        Value::Number(n) => {
                            if (-9223372036854775808.0..9223372036854775808.0).contains(n) {
                                (*n as i64).to_string()
                            } else {
                                i64::MIN.to_string()
                            }
                        }
                        _ => continue,
                    };
                    object.insert(key, lua_to_json(item, depth + 1)?);
                }
                Json::Object(object)
            }
        }
        _ => Json::Null,
    })
}

fn number_to_json(d: f64) -> serde_json::Value {
    // `d == static_cast<int64_t>(d)` in the original: only values
    // inside int64 range convert (2^63 itself stays a double;
    // a saturating Rust cast would wrongly give i64::MAX).
    if (-9223372036854775808.0..9223372036854775808.0).contains(&d) && d == d.trunc() {
        serde_json::Value::from(d as i64)
    } else {
        // NaN/infinity: nlohmann dump() emits null for these.
        serde_json::Number::from_f64(d).map_or(serde_json::Value::Null, serde_json::Value::Number)
    }
}

fn key_as_array_index(key: &Value) -> Option<usize> {
    let k = match key {
        Value::Integer(i) => *i as f64,
        Value::Number(n) => *n,
        _ => return None,
    };
    if k >= 1.0 && k == k.trunc() && k <= usize::MAX as f64 {
        Some(k as usize)
    } else {
        None
    }
}

/// Decode failures split the way the original does: nlohmann
/// `parse_error` is caught and becomes nil, while `out_of_range`
/// (a number outside double range, over- or underflow) is not
/// caught and raises into Lua.
enum JsonDecodeError {
    Parse,
    OutOfRange,
    Lua(mlua::Error),
}

impl From<mlua::Error> for JsonDecodeError {
    fn from(error: mlua::Error) -> Self {
        Self::Lua(error)
    }
}

type JsonResult<T> = std::result::Result<T, JsonDecodeError>;

/// `nlohmann::json::parse` + `valueToLua` from `lua_api_json.cpp`,
/// written out because serde_json diverges from nlohmann on
/// inputs scripts can reach: the 128-level recursion limit,
/// `-0` reading as a float instead of integer 0, subnormal/
/// underflow results succeeding instead of `out_of_range`, a NUL
/// byte outside a string ending the input, and UTF-16/32 BOM
/// transcoding. Null becomes nil (so nulls inside arrays leave
/// holes and object keys vanish), unsigned values wrap through
/// int64 like `get<int64_t>()`, duplicate keys keep the last.
struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl JsonParser<'_> {
    /// Next byte, with NUL counting as end of input the way
    /// nlohmann's input adapter reports it.
    fn peek(&self) -> Option<u8> {
        match self.bytes.get(self.pos) {
            Some(0) | None => None,
            Some(byte) => Some(*byte),
        }
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn literal(&mut self, text: &str) -> JsonResult<()> {
        if self.bytes[self.pos..].starts_with(text.as_bytes()) {
            self.pos += text.len();
            Ok(())
        } else {
            Err(JsonDecodeError::Parse)
        }
    }

    fn parse_document(&mut self, lua: &Lua) -> JsonResult<Value> {
        let value = self.parse_value(lua, 0)?;
        self.skip_ws();
        if self.peek().is_some() {
            return Err(JsonDecodeError::Parse);
        }
        Ok(value)
    }

    fn parse_value(&mut self, lua: &Lua, depth: usize) -> JsonResult<Value> {
        if depth > JSON_DECODE_MAX_DEPTH {
            return Err(JsonDecodeError::Parse);
        }
        self.skip_ws();
        match self.peek().ok_or(JsonDecodeError::Parse)? {
            b'n' => {
                self.literal("null")?;
                Ok(Value::Nil)
            }
            b't' => {
                self.literal("true")?;
                Ok(Value::Boolean(true))
            }
            b'f' => {
                self.literal("false")?;
                Ok(Value::Boolean(false))
            }
            b'"' => Ok(Value::String(lua.create_string(self.parse_string()?)?)),
            b'[' => {
                self.pos += 1;
                let table = lua.create_table()?;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(Value::Table(table));
                }
                let mut index = 1;
                loop {
                    let value = self.parse_value(lua, depth + 1)?;
                    table.set(index, value)?;
                    index += 1;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(Value::Table(table));
                        }
                        _ => return Err(JsonDecodeError::Parse),
                    }
                }
            }
            b'{' => {
                self.pos += 1;
                let table = lua.create_table()?;
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(Value::Table(table));
                }
                loop {
                    self.skip_ws();
                    if self.peek() != Some(b'"') {
                        return Err(JsonDecodeError::Parse);
                    }
                    let key = self.parse_string()?;
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return Err(JsonDecodeError::Parse);
                    }
                    self.pos += 1;
                    let value = self.parse_value(lua, depth + 1)?;
                    table.set(key, value)?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(Value::Table(table));
                        }
                        _ => return Err(JsonDecodeError::Parse),
                    }
                }
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(JsonDecodeError::Parse),
        }
    }

    fn parse_string(&mut self) -> JsonResult<String> {
        // Opening quote checked by the caller.
        self.pos += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let byte = self.peek().ok_or(JsonDecodeError::Parse)?;
            self.pos += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let escape = self.peek().ok_or(JsonDecodeError::Parse)?;
                    self.pos += 1;
                    match escape {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let codepoint = self.parse_hex4()?;
                            let codepoint = if (0xd800..=0xdbff).contains(&codepoint) {
                                // High surrogate: a low one must follow.
                                if self.peek() != Some(b'\\') {
                                    return Err(JsonDecodeError::Parse);
                                }
                                self.pos += 1;
                                if self.peek() != Some(b'u') {
                                    return Err(JsonDecodeError::Parse);
                                }
                                self.pos += 1;
                                let low = self.parse_hex4()?;
                                if !(0xdc00..=0xdfff).contains(&low) {
                                    return Err(JsonDecodeError::Parse);
                                }
                                0x10000 + ((codepoint - 0xd800) << 10) + (low - 0xdc00)
                            } else if (0xdc00..=0xdfff).contains(&codepoint) {
                                return Err(JsonDecodeError::Parse);
                            } else {
                                codepoint
                            };
                            let ch = char::from_u32(codepoint).ok_or(JsonDecodeError::Parse)?;
                            let mut buffer = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
                        }
                        _ => return Err(JsonDecodeError::Parse),
                    }
                }
                0x00..=0x1f => return Err(JsonDecodeError::Parse),
                _ => out.push(byte),
            }
        }
        // Raw bytes must be valid UTF-8, as nlohmann requires.
        String::from_utf8(out).map_err(|_| JsonDecodeError::Parse)
    }

    fn parse_hex4(&mut self) -> JsonResult<u32> {
        let mut value = 0u32;
        for _ in 0..4 {
            let byte = self.peek().ok_or(JsonDecodeError::Parse)?;
            let digit = (byte as char).to_digit(16).ok_or(JsonDecodeError::Parse)?;
            value = value * 16 + digit;
            self.pos += 1;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> JsonResult<Value> {
        let start = self.pos;
        let negative = self.peek() == Some(b'-');
        if negative {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(JsonDecodeError::Parse),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonDecodeError::Parse);
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonDecodeError::Parse);
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let token = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| JsonDecodeError::Parse)?;
        if is_float {
            let value: f64 = token.parse().map_err(|_| JsonDecodeError::Parse)?;
            // strtod sets ERANGE for overflow and for subnormal
            // or zero results from a nonzero mantissa; nlohmann
            // turns both into out_of_range.
            let mantissa_nonzero = token
                .split(['e', 'E'])
                .next()
                .is_some_and(|mantissa| mantissa.bytes().any(|b| (b'1'..=b'9').contains(&b)));
            if value.is_infinite() || (mantissa_nonzero && value.abs() < f64::MIN_POSITIVE) {
                return Err(JsonDecodeError::OutOfRange);
            }
            return Ok(Value::Number(value));
        }
        let digits = token.strip_prefix('-').unwrap_or(token);
        let mut magnitude: u64 = 0;
        let mut overflow = false;
        for digit in digits.bytes() {
            match magnitude
                .checked_mul(10)
                .and_then(|m| m.checked_add(u64::from(digit - b'0')))
            {
                Some(next) => magnitude = next,
                None => overflow = true,
            }
        }
        if overflow {
            // Past uint64 the original falls back to double,
            // raising out_of_range when even that overflows.
            let value: f64 = token.parse().map_err(|_| JsonDecodeError::Parse)?;
            if value.is_infinite() {
                return Err(JsonDecodeError::OutOfRange);
            }
            return Ok(Value::Number(value));
        }
        if negative {
            if magnitude <= 1 << 63 {
                // Includes -0, which nlohmann reads as integer 0.
                Ok(Value::Integer(-(magnitude as i128) as i64))
            } else {
                let value: f64 = token.parse().map_err(|_| JsonDecodeError::Parse)?;
                Ok(Value::Number(value))
            }
        } else {
            Ok(Value::Integer(magnitude as i64))
        }
    }
}

/// nlohmann's input adapter transcodes UTF-16/32 input marked
/// with a BOM (and skips a UTF-8 BOM); ill-formed sequences are
/// a parse error.
fn json_input_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return Some(rest.to_vec());
    }
    let (rest, width, big_endian) =
        if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe, 0x00, 0x00]) {
            (rest, 4, false)
        } else if let Some(rest) = bytes.strip_prefix(&[0x00, 0x00, 0xfe, 0xff]) {
            (rest, 4, true)
        } else if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
            (rest, 2, false)
        } else if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
            (rest, 2, true)
        } else {
            return Some(bytes.to_vec());
        };
    if rest.len() % width != 0 {
        return None;
    }
    let mut text = String::new();
    if width == 2 {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|chunk| {
                if big_endian {
                    u16::from_be_bytes([chunk[0], chunk[1]])
                } else {
                    u16::from_le_bytes([chunk[0], chunk[1]])
                }
            })
            .collect();
        for decoded in char::decode_utf16(units) {
            text.push(decoded.ok()?);
        }
    } else {
        for chunk in rest.chunks_exact(4) {
            let codepoint = if big_endian {
                u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
            } else {
                u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
            };
            text.push(char::from_u32(codepoint)?);
        }
    }
    Some(text.into_bytes())
}

/// nlohmann `dump()` float spelling over serde_json output:
/// Grisu2 digits and notation (see `rme_data::grisu2`), so
/// encoded bytes match the original even where ryu's shortest
/// decimal differs from Grisu2's.
fn nlohmann_float_format(encoded: &str) -> String {
    rme_data::grisu2::rewrite_json_floats(encoded)
}

/// `LuaAPI::registerJson`: global `json` table with
/// encode/encode_pretty/decode. Decode parse failures return
/// nil, as in the original; an out-of-range number raises.
pub fn register_json(lua: &Lua) -> Result<()> {
    let json = lua.create_table()?;
    json.set(
        "encode",
        lua.create_function(|_, value: Value| {
            let value = lua_to_json(&value, 0)?;
            Ok(nlohmann_float_format(
                &serde_json::to_string(&value).unwrap_or_else(|_| "null".to_owned()),
            ))
        })?,
    )?;
    json.set(
        "encode_pretty",
        lua.create_function(|_, value: Value| {
            let value = lua_to_json(&value, 0)?;
            // nlohmann dump(4): 4-space indent (serde_json's
            // default pretty is 2).
            let mut out = Vec::new();
            let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
            let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
            serde::Serialize::serialize(&value, &mut serializer).map_err(mlua::Error::external)?;
            Ok(nlohmann_float_format(
                &String::from_utf8(out).map_err(mlua::Error::external)?,
            ))
        })?,
    )?;
    json.set(
        "decode",
        lua.create_function(|lua, value: Value| {
            // sol2 converts a number argument to its Lua string
            // form; other non-string types raise. The string
            // itself is bytes: invalid UTF-8 is a nlohmann
            // parse_error (nil), not an argument error.
            let bytes = match value {
                Value::String(text) => text.as_bytes().to_vec(),
                Value::Integer(number) => number.to_string().into_bytes(),
                // lua_tolstring spelling (%.14g), so a float
                // argument decodes from its 14-digit form.
                Value::Number(number) => {
                    crate::table_helpers::lua_float_string(number).into_bytes()
                }
                _ => {
                    return Err(mlua::Error::RuntimeError(
                        "json.decode: expected string".to_owned(),
                    ))
                }
            };
            let Some(bytes) = json_input_bytes(&bytes) else {
                return Ok(Value::Nil);
            };
            let mut parser = JsonParser {
                bytes: &bytes,
                pos: 0,
            };
            match parser.parse_document(lua) {
                Ok(value) => Ok(value),
                Err(JsonDecodeError::Parse) => Ok(Value::Nil),
                Err(JsonDecodeError::OutOfRange) => Err(mlua::Error::RuntimeError(
                    "json.decode: number out of range".to_owned(),
                )),
                Err(JsonDecodeError::Lua(error)) => Err(error),
            }
        })?,
    )?;
    lua.globals().set("json", json)
}

use crate::fast_noise::{
    CellularDistanceFunction, CellularReturnType, DomainWarpType, FastNoiseLite, FractalType,
    NoiseType,
};

use crate::table_helpers::{
    get_or as opt_get, get_or_sol_int, SolInt, SolOptionalFloat, SolOptionalInt, SolOptionalString,
    SolOptionalTable,
};

fn resolve_noise_type(name: &str) -> NoiseType {
    match name {
        "perlin" => NoiseType::Perlin,
        "simplex" | "opensimplex" => NoiseType::OpenSimplex2,
        "value" => NoiseType::Value,
        "cellular" => NoiseType::Cellular,
        _ => NoiseType::OpenSimplex2,
    }
}

fn resolve_cellular_distance(name: &str) -> CellularDistanceFunction {
    match name {
        "euclidean" | "euclideanSq" => CellularDistanceFunction::EuclideanSq,
        "manhattan" => CellularDistanceFunction::Manhattan,
        "hybrid" => CellularDistanceFunction::Hybrid,
        _ => CellularDistanceFunction::EuclideanSq,
    }
}

fn resolve_cellular_return(name: &str) -> CellularReturnType {
    match name {
        "cellValue" => CellularReturnType::CellValue,
        "distance" => CellularReturnType::Distance,
        "distance2" => CellularReturnType::Distance2,
        "distance2Add" => CellularReturnType::Distance2Add,
        "distance2Sub" => CellularReturnType::Distance2Sub,
        "distance2Mul" => CellularReturnType::Distance2Mul,
        "distance2Div" => CellularReturnType::Distance2Div,
        _ => CellularReturnType::Distance,
    }
}

fn resolve_domain_warp_type(name: &str) -> DomainWarpType {
    match name {
        "simplex" | "opensimplex" => DomainWarpType::OpenSimplex2,
        "simplexReduced" => DomainWarpType::OpenSimplex2Reduced,
        "basic" => DomainWarpType::BasicGrid,
        _ => DomainWarpType::OpenSimplex2,
    }
}

fn noise_generator(
    seed: Option<i32>,
    noise_type: NoiseType,
    frequency: Option<f32>,
) -> FastNoiseLite {
    let mut noise = FastNoiseLite::default();
    noise.set_seed(seed.unwrap_or(1337));
    noise.set_noise_type(noise_type);
    noise.set_frequency(frequency.unwrap_or(0.01));
    noise
}

/// `configureFbm` from `lua_api_noise.cpp`.
fn configure_fbm(noise: &mut FastNoiseLite, opts: &Table) {
    noise.set_frequency(opt_get(opts, "frequency", 0.01f32));
    noise.set_fractal_octaves(get_or_sol_int(opts, "octaves", 4));
    noise.set_fractal_lacunarity(opt_get(opts, "lacunarity", 2.0f32));
    noise.set_fractal_gain(opt_get(opts, "gain", 0.5f32));
    let noise_type = opt_get(opts, "noiseType", "simplex".to_owned());
    noise.set_noise_type(resolve_noise_type(&noise_type));
}

fn fbm_generator(seed: Option<i32>, options: Option<Table>, fractal: FractalType) -> FastNoiseLite {
    let mut noise = FastNoiseLite::default();
    noise.set_seed(seed.unwrap_or(1337));
    noise.set_fractal_type(fractal);
    if fractal == FractalType::Ridged {
        // ridged forces OpenSimplex2 and ignores any noiseType
        // option, unlike fbm's configureFbm.
        noise.set_noise_type(NoiseType::OpenSimplex2);
    }
    match &options {
        Some(opts) if fractal == FractalType::FBm => configure_fbm(&mut noise, opts),
        Some(opts) => {
            noise.set_frequency(opt_get(opts, "frequency", 0.01f32));
            noise.set_fractal_octaves(get_or_sol_int(opts, "octaves", 4));
            noise.set_fractal_lacunarity(opt_get(opts, "lacunarity", 2.0f32));
            noise.set_fractal_gain(opt_get(opts, "gain", 0.5f32));
        }
        None => {
            noise.set_frequency(0.01);
            noise.set_fractal_octaves(4);
            noise.set_noise_type(NoiseType::OpenSimplex2);
        }
    }
    noise
}

/// `std::lerp(float, float, float)` as libstdc++ implements it:
/// opposite-sign endpoints interpolate as `t*b + (1-t)*a` (so
/// `lerp(3e38, -3e38, 0.5)` is 0, not -inf from `b - a`), `t == 1`
/// returns `b` exactly, and the result is clamped monotonic near
/// `t == 1` otherwise.
fn std_lerp(a: f32, b: f32, t: f32) -> f32 {
    if (a <= 0.0 && b >= 0.0) || (a >= 0.0 && b <= 0.0) {
        return t * b + (1.0 - t) * a;
    }
    if t == 1.0 {
        return b;
    }
    let x = a + t * (b - a);
    if (t > 1.0) == (b > a) {
        if b < x {
            x
        } else {
            b
        }
    } else if b > x {
        x
    } else {
        b
    }
}

/// `LuaAPI::registerNoise`: global `noise` table over FastNoiseLite
/// (see `fast_noise`). `clearCache` is a no-op: the original's
/// generator cache is never read by any noise function. Argument
/// conversion follows sol2: `sol::optional<T>` arguments treat a
/// wrongly-typed value as absent, and int arguments/options wrap
/// through int64 to 32 bits.
pub fn register_noise(lua: &Lua) -> Result<()> {
    let noise = lua.create_table()?;

    macro_rules! noise_2d {
        ($name:literal, $ty:expr) => {
            noise.set(
                $name,
                lua.create_function(
                    |_, (x, y, seed, frequency): (f32, f32, SolOptionalInt, SolOptionalFloat)| {
                        Ok(noise_generator(seed.0, $ty, frequency.0).get_noise_2d(x, y))
                    },
                )?,
            )?;
        };
    }
    macro_rules! noise_3d {
        ($name:literal, $ty:expr) => {
            noise.set(
                $name,
                lua.create_function(
                    |_,
                     (x, y, z, seed, frequency): (
                        f32,
                        f32,
                        f32,
                        SolOptionalInt,
                        SolOptionalFloat,
                    )| {
                        Ok(noise_generator(seed.0, $ty, frequency.0).get_noise_3d(x, y, z))
                    },
                )?,
            )?;
        };
    }
    noise_2d!("perlin", NoiseType::Perlin);
    noise_3d!("perlin3d", NoiseType::Perlin);
    noise_2d!("simplex", NoiseType::OpenSimplex2);
    noise_3d!("simplex3d", NoiseType::OpenSimplex2);
    noise_2d!("simplexSmooth", NoiseType::OpenSimplex2S);
    noise_3d!("cellular3d", NoiseType::Cellular);
    noise_2d!("value", NoiseType::Value);
    noise_2d!("valueCubic", NoiseType::ValueCubic);

    noise.set(
        "cellular",
        lua.create_function(
            |_,
             (x, y, seed, frequency, distance, ret): (
                f32,
                f32,
                SolOptionalInt,
                SolOptionalFloat,
                SolOptionalString,
                SolOptionalString,
            )| {
                let mut gen = noise_generator(seed.0, NoiseType::Cellular, frequency.0);
                gen.set_cellular_distance_function(resolve_cellular_distance(
                    distance.0.as_deref().unwrap_or("euclidean"),
                ));
                gen.set_cellular_return_type(resolve_cellular_return(
                    ret.0.as_deref().unwrap_or("distance"),
                ));
                Ok(gen.get_noise_2d(x, y))
            },
        )?,
    )?;

    noise.set(
        "fbm",
        lua.create_function(
            |_, (x, y, seed, options): (f32, f32, SolOptionalInt, SolOptionalTable)| {
                Ok(fbm_generator(seed.0, options.0, FractalType::FBm).get_noise_2d(x, y))
            },
        )?,
    )?;
    noise.set(
        "fbm3d",
        lua.create_function(
            |_, (x, y, z, seed, options): (f32, f32, f32, SolOptionalInt, SolOptionalTable)| {
                Ok(fbm_generator(seed.0, options.0, FractalType::FBm).get_noise_3d(x, y, z))
            },
        )?,
    )?;
    noise.set(
        "ridged",
        lua.create_function(
            |_, (x, y, seed, options): (f32, f32, SolOptionalInt, SolOptionalTable)| {
                Ok(fbm_generator(seed.0, options.0, FractalType::Ridged).get_noise_2d(x, y))
            },
        )?,
    )?;

    noise.set(
        "warp",
        lua.create_function(
            |lua, (x, y, seed, options): (f32, f32, SolOptionalInt, SolOptionalTable)| {
                let mut gen = FastNoiseLite::default();
                gen.set_seed(seed.0.unwrap_or(1337));
                let (mut amplitude, mut frequency) = (30.0f32, 0.01f32);
                match &options.0 {
                    Some(opts) => {
                        amplitude = opt_get(opts, "amplitude", 30.0f32);
                        frequency = opt_get(opts, "frequency", 0.01f32);
                        let warp_type = opt_get(opts, "type", "simplex".to_owned());
                        gen.set_domain_warp_type(resolve_domain_warp_type(&warp_type));
                    }
                    None => gen.set_domain_warp_type(DomainWarpType::OpenSimplex2),
                }
                gen.set_domain_warp_amp(amplitude);
                gen.set_frequency(frequency);
                let (mut x, mut y) = (x, y);
                gen.domain_warp_2d(&mut x, &mut y);
                let result = lua.create_table()?;
                result.set("x", x)?;
                result.set("y", y)?;
                Ok(result)
            },
        )?,
    )?;

    noise.set(
        "normalize",
        lua.create_function(
            |_, (value, min, max): (f32, SolOptionalFloat, SolOptionalFloat)| {
                let (min, max) = (min.0.unwrap_or(0.0), max.0.unwrap_or(1.0));
                Ok(std_lerp(min, max, (value + 1.0) * 0.5))
            },
        )?,
    )?;
    noise.set(
        "threshold",
        lua.create_function(|_, (value, threshold): (f32, f32)| Ok(value >= threshold))?,
    )?;
    noise.set(
        "map",
        lua.create_function(
            |_, (value, in_min, in_max, out_min, out_max): (f32, f32, f32, f32, f32)| {
                let t = (value - in_min) / (in_max - in_min);
                Ok(std_lerp(out_min, out_max, t))
            },
        )?,
    )?;
    noise.set(
        "clamp",
        lua.create_function(|_, (value, min, max): (f32, f32, f32)| {
            Ok(if value < min {
                min
            } else if value > max {
                max
            } else {
                value
            })
        })?,
    )?;
    noise.set(
        "lerp",
        lua.create_function(|_, (a, b, t): (f32, f32, f32)| Ok(std_lerp(a, b, t)))?,
    )?;
    noise.set(
        "smoothstep",
        lua.create_function(|_, (edge0, edge1, x): (f32, f32, f32)| {
            // The original's two ifs; clamp matches, NaN included.
            let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
            Ok(t * t * (3.0 - 2.0 * t))
        })?,
    )?;
    noise.set("clearCache", lua.create_function(|_, ()| Ok(()))?)?;

    noise.set(
        "generateGrid",
        lua.create_function(
            |lua, (x1, y1, x2, y2, options): (SolInt, SolInt, SolInt, SolInt, SolOptionalTable)| {
                let (x1, y1, x2, y2) = (x1.0, y1.0, x2.0, y2.0);
                let mut gen = FastNoiseLite::default();
                match &options.0 {
                    Some(opts) => {
                        gen.set_seed(get_or_sol_int(opts, "seed", 1337));
                        gen.set_frequency(opt_get(opts, "frequency", 0.01f32));
                        let noise_type = opt_get(opts, "noiseType", "simplex".to_owned());
                        gen.set_noise_type(resolve_noise_type(&noise_type));
                        let fractal = opt_get(opts, "fractal", "none".to_owned());
                        if fractal == "fbm" {
                            gen.set_fractal_type(FractalType::FBm);
                            gen.set_fractal_octaves(get_or_sol_int(opts, "octaves", 4));
                            gen.set_fractal_lacunarity(opt_get(opts, "lacunarity", 2.0f32));
                            gen.set_fractal_gain(opt_get(opts, "gain", 0.5f32));
                        } else if fractal == "ridged" {
                            gen.set_fractal_type(FractalType::Ridged);
                            gen.set_fractal_octaves(get_or_sol_int(opts, "octaves", 4));
                        }
                    }
                    None => {
                        gen.set_seed(1337);
                        gen.set_frequency(0.01);
                        gen.set_noise_type(NoiseType::OpenSimplex2);
                    }
                }
                // i64 counters: the original's int ++ overflows
                // (UB) when x2/y2 is INT_MAX; a one-cell grid at
                // INT_MAX terminates here instead.
                let result = lua.create_table()?;
                let mut row_index = 1i64;
                let mut y = i64::from(y1);
                while y <= i64::from(y2) {
                    let row = lua.create_table()?;
                    let mut col_index = 1i64;
                    let mut x = i64::from(x1);
                    while x <= i64::from(x2) {
                        row.set(
                            col_index,
                            gen.get_noise_2d(x as i32 as f32, y as i32 as f32),
                        )?;
                        col_index += 1;
                        x += 1;
                    }
                    result.set(row_index, row)?;
                    row_index += 1;
                    y += 1;
                }
                Ok(result)
            },
        )?,
    )?;

    lua.globals().set("noise", noise)
}
