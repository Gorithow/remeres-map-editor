//! `artprovider`, `sprites.h` and `gl_compat` headless.
//!
//! The original registers an `ArtProvider : wxArtProvider` whose
//! `CreateBitmap(id, client, size)` ignores the requested size and
//! returns one of the XPM icons compiled in from `icons/`, gated on
//! the art client: brush/toolbar icons only for `wxART_TOOLBAR`, the
//! mini action icons only for `wxART_LIST`, and the creature/item
//! indicator icons only for `wxART_OTHER`. Anything else (unknown id,
//! or a known id under the wrong client) is `wxNullBitmap`.
//!
//! Here the same XPM files are embedded verbatim under
//! `assets/icons/` and decoded to RGBA on demand, so the GUI draws
//! the original bitmaps instead of icon names. `sprites.h` adds the
//! negative editor-sprite id space (from -1000) and the two
//! selection-marker checkerboards; the remaining editor sprites are
//! PNG data from `pngfiles` (see `crate::png_files`, which also
//! resolves every editor sprite to its bitmap). `gl_compat`
//! is just the two OpenGL constants Windows' `gl.h` lacks.

/// `GL_CLAMP_TO_EDGE` (`gl_compat.h`).
pub const GL_CLAMP_TO_EDGE: i32 = 0x812F;
/// `GL_BGRA` (`gl_compat.h`).
pub const GL_BGRA: i32 = 0x80E1;

/// One decoded art bitmap: RGBA, row-major, top row first.
/// Transparent XPM pixels (`c None`) decode to `[0, 0, 0, 0]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl ArtBitmap {
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = ((y * self.width + x) * 4) as usize;
        Some([
            self.rgba[at],
            self.rgba[at + 1],
            self.rgba[at + 2],
            self.rgba[at + 3],
        ])
    }
}

/// The `wxArtClient` values `CreateBitmap` branches on. Any other
/// client (`wxART_MENU`, `wxART_BUTTON`, ...) falls through to
/// `wxNullBitmap` in the original, modelled by [`ArtClient::Other`]
/// only matching the `wxART_OTHER` branch — use
/// [`ArtProvider::create_bitmap`] with a client string for the
/// fall-through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtClient {
    /// `wxART_TOOLBAR`
    Toolbar,
    /// `wxART_LIST`
    List,
    /// `wxART_OTHER`
    Other,
}

impl ArtClient {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Toolbar => "wxART_TOOLBAR",
            Self::List => "wxART_LIST",
            Self::Other => "wxART_OTHER",
        }
    }

    pub fn from_client_str(client: &str) -> Option<Self> {
        match client {
            "wxART_TOOLBAR" => Some(Self::Toolbar),
            "wxART_LIST" => Some(Self::List),
            "wxART_OTHER" => Some(Self::Other),
            _ => None,
        }
    }
}

/// The art ids from `artprovider.h`. `wxART_MAKE_ART_ID(ART_X)`
/// stringifies to `"ART_X"`, so the id is its own name — including
/// the original's `ART_NOLOOUT_BRUSH` typo (for "no logout").
pub mod art_id {
    pub const ART_CIRCULAR: &str = "ART_CIRCULAR";
    pub const ART_CIRCULAR_1: &str = "ART_CIRCULAR_1";
    pub const ART_CIRCULAR_2: &str = "ART_CIRCULAR_2";
    pub const ART_CIRCULAR_3: &str = "ART_CIRCULAR_3";
    pub const ART_CIRCULAR_4: &str = "ART_CIRCULAR_4";
    pub const ART_CIRCULAR_5: &str = "ART_CIRCULAR_5";
    pub const ART_CIRCULAR_6: &str = "ART_CIRCULAR_6";
    pub const ART_CIRCULAR_7: &str = "ART_CIRCULAR_7";
    pub const ART_NOLOOUT_BRUSH: &str = "ART_NOLOOUT_BRUSH";
    pub const ART_NOPVP_BRUSH: &str = "ART_NOPVP_BRUSH";
    pub const ART_POSITION_GO: &str = "ART_POSITION_GO";
    pub const ART_PVP_BRUSH: &str = "ART_PVP_BRUSH";
    pub const ART_PZ_BRUSH: &str = "ART_PZ_BRUSH";
    pub const ART_RECTANGULAR: &str = "ART_RECTANGULAR";
    pub const ART_RECTANGULAR_1: &str = "ART_RECTANGULAR_1";
    pub const ART_RECTANGULAR_2: &str = "ART_RECTANGULAR_2";
    pub const ART_RECTANGULAR_3: &str = "ART_RECTANGULAR_3";
    pub const ART_RECTANGULAR_4: &str = "ART_RECTANGULAR_4";
    pub const ART_RECTANGULAR_5: &str = "ART_RECTANGULAR_5";
    pub const ART_RECTANGULAR_6: &str = "ART_RECTANGULAR_6";
    pub const ART_RECTANGULAR_7: &str = "ART_RECTANGULAR_7";
    pub const ART_HOOKS_TOOLBAR: &str = "ART_HOOKS_TOOLBAR";
    pub const ART_PICKUPABLE_TOOLBAR: &str = "ART_PICKUPABLE_TOOLBAR";
    pub const ART_MOVEABLE_TOOLBAR: &str = "ART_MOVEABLE_TOOLBAR";
    pub const ART_MONSTERS: &str = "ART_MONSTERS";
    pub const ART_NPCS: &str = "ART_NPCS";
    pub const ART_HOUSE_EXIT: &str = "ART_HOUSE_EXIT";
    pub const ART_PICKUPABLE: &str = "ART_PICKUPABLE";
    pub const ART_MOVEABLE: &str = "ART_MOVEABLE";
    pub const ART_PICKUPABLE_MOVEABLE: &str = "ART_PICKUPABLE_MOVEABLE";
    pub const ART_AVOIDABLE: &str = "ART_AVOIDABLE";
    pub const ART_MOVE: &str = "ART_MOVE";
    pub const ART_REMOTE: &str = "ART_REMOTE";
    pub const ART_SELECT: &str = "ART_SELECT";
    pub const ART_UNSELECT: &str = "ART_UNSELECT";
    pub const ART_DELETE: &str = "ART_DELETE";
    pub const ART_CUT: &str = "ART_CUT";
    pub const ART_PASTE: &str = "ART_PASTE";
    pub const ART_RANDOMIZE: &str = "ART_RANDOMIZE";
    pub const ART_BORDERIZE: &str = "ART_BORDERIZE";
    pub const ART_DRAW: &str = "ART_DRAW";
    pub const ART_ERASE: &str = "ART_ERASE";
    pub const ART_SWITCH: &str = "ART_SWITCH";
    pub const ART_ROTATE: &str = "ART_ROTATE";
    pub const ART_REPLACE: &str = "ART_REPLACE";
    pub const ART_CHANGE: &str = "ART_CHANGE";
}

/// (client, id, embedded XPM) in `CreateBitmap` branch order.
/// `ART_CIRCULAR`/`ART_RECTANGULAR` alias the `_4` bitmaps, as in
/// the original; the requested size is ignored there and here.
const ART_TABLE: &[(ArtClient, &str, &str)] = &[
    (
        ArtClient::Toolbar,
        art_id::ART_CIRCULAR,
        include_str!("../assets/icons/circular_4.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_CIRCULAR_1,
        include_str!("../assets/icons/circular_1.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_CIRCULAR_2,
        include_str!("../assets/icons/circular_2.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_CIRCULAR_3,
        include_str!("../assets/icons/circular_3.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_CIRCULAR_4,
        include_str!("../assets/icons/circular_4.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_CIRCULAR_5,
        include_str!("../assets/icons/circular_5.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_CIRCULAR_6,
        include_str!("../assets/icons/circular_6.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_CIRCULAR_7,
        include_str!("../assets/icons/circular_7.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_NOLOOUT_BRUSH,
        include_str!("../assets/icons/nologout_zone.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_NOPVP_BRUSH,
        include_str!("../assets/icons/nopvp_zone.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_POSITION_GO,
        include_str!("../assets/icons/position_go.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_PVP_BRUSH,
        include_str!("../assets/icons/pvp_zone.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_PZ_BRUSH,
        include_str!("../assets/icons/protected_zone.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_RECTANGULAR,
        include_str!("../assets/icons/rectangular_4.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_RECTANGULAR_1,
        include_str!("../assets/icons/rectangular_1.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_RECTANGULAR_2,
        include_str!("../assets/icons/rectangular_2.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_RECTANGULAR_3,
        include_str!("../assets/icons/rectangular_3.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_RECTANGULAR_4,
        include_str!("../assets/icons/rectangular_4.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_RECTANGULAR_5,
        include_str!("../assets/icons/rectangular_5.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_RECTANGULAR_6,
        include_str!("../assets/icons/rectangular_6.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_RECTANGULAR_7,
        include_str!("../assets/icons/rectangular_7.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_HOOKS_TOOLBAR,
        include_str!("../assets/icons/toolbar_hooks.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_PICKUPABLE_TOOLBAR,
        include_str!("../assets/icons/toolbar_pickupables.xpm"),
    ),
    (
        ArtClient::Toolbar,
        art_id::ART_MOVEABLE_TOOLBAR,
        include_str!("../assets/icons/toolbar_moveables.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_MOVE,
        include_str!("../assets/icons/mini_move.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_REMOTE,
        include_str!("../assets/icons/mini_remote.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_SELECT,
        include_str!("../assets/icons/mini_select.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_UNSELECT,
        include_str!("../assets/icons/mini_unselect.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_DELETE,
        include_str!("../assets/icons/mini_delete.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_CUT,
        include_str!("../assets/icons/mini_cut.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_PASTE,
        include_str!("../assets/icons/mini_paste.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_RANDOMIZE,
        include_str!("../assets/icons/mini_randomize.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_BORDERIZE,
        include_str!("../assets/icons/mini_borderize.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_DRAW,
        include_str!("../assets/icons/mini_draw.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_ERASE,
        include_str!("../assets/icons/mini_erase.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_SWITCH,
        include_str!("../assets/icons/mini_switch.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_ROTATE,
        include_str!("../assets/icons/mini_rotate.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_REPLACE,
        include_str!("../assets/icons/mini_replace.xpm"),
    ),
    (
        ArtClient::List,
        art_id::ART_CHANGE,
        include_str!("../assets/icons/mini_change.xpm"),
    ),
    (
        ArtClient::Other,
        art_id::ART_MONSTERS,
        include_str!("../assets/icons/monsters.xpm"),
    ),
    (
        ArtClient::Other,
        art_id::ART_NPCS,
        include_str!("../assets/icons/npcs.xpm"),
    ),
    (
        ArtClient::Other,
        art_id::ART_HOUSE_EXIT,
        include_str!("../assets/icons/house_exit.xpm"),
    ),
    (
        ArtClient::Other,
        art_id::ART_PICKUPABLE,
        include_str!("../assets/icons/pickupable.xpm"),
    ),
    (
        ArtClient::Other,
        art_id::ART_MOVEABLE,
        include_str!("../assets/icons/moveable.xpm"),
    ),
    (
        ArtClient::Other,
        art_id::ART_PICKUPABLE_MOVEABLE,
        include_str!("../assets/icons/pickupable_moveable.xpm"),
    ),
    (
        ArtClient::Other,
        art_id::ART_AVOIDABLE,
        include_str!("../assets/icons/avoidable.xpm"),
    ),
];

/// `ArtProvider`: stateless, like the original.
pub struct ArtProvider;

impl ArtProvider {
    /// `CreateBitmap(id, client, size)`: size ignored, `None` is
    /// `wxNullBitmap` (unknown id, wrong client, or a client the
    /// original has no branch for).
    pub fn create_bitmap(id: &str, client: &str) -> Option<ArtBitmap> {
        let client = ArtClient::from_client_str(client)?;
        Self::bitmap(id, client)
    }

    pub fn bitmap(id: &str, client: ArtClient) -> Option<ArtBitmap> {
        let (_, _, xpm) = ART_TABLE
            .iter()
            .find(|(entry_client, entry_id, _)| *entry_client == client && *entry_id == id)?;
        decode_xpm(xpm)
    }

    /// Every (client, id) pair the provider answers, in branch order.
    pub fn ids() -> impl Iterator<Item = (ArtClient, &'static str)> {
        ART_TABLE.iter().map(|(client, id, _)| (*client, *id))
    }
}

/// Decode the XPM subset the embedded icons use: a
/// `"<width> <height> <colors> <chars-per-pixel>"` header, colour
/// lines `"<key> c <color>"` (also `s`/`m`/`g` keys are skipped to
/// the `c` entry when present), then pixel rows. Colours are
/// `#rgb`/`#rrggbb`/`#rrrgggbbb`/`#rrrrggggbbbb`, `None`
/// (transparent) or an X11 name from the small set the icons use
/// (`black`, `white`, `magenta`, `DimGray`, `grayNN`).
pub fn decode_xpm(xpm: &str) -> Option<ArtBitmap> {
    let strings: Vec<&str> = xpm
        .lines()
        .filter_map(|line| {
            let start = line.find('"')? + 1;
            let end = line.rfind('"')?;
            (end >= start).then(|| &line[start..end])
        })
        .collect();
    let header: Vec<u32> = strings
        .first()?
        .split_whitespace()
        .filter_map(|part| part.parse().ok())
        .collect();
    let (width, height, colors, chars) = match header.as_slice() {
        [width, height, colors, chars, ..] => (*width, *height, *colors, *chars as usize),
        _ => return None,
    };
    if chars == 0 || strings.len() < 1 + colors as usize + height as usize {
        return None;
    }
    let mut palette: Vec<(&str, [u8; 4])> = Vec::with_capacity(colors as usize);
    for line in &strings[1..1 + colors as usize] {
        if line.len() < chars {
            return None;
        }
        let (key, rest) = line.split_at(chars);
        let mut tokens = rest.split_whitespace();
        let mut color = None;
        while let Some(token) = tokens.next() {
            if token == "c" {
                color = tokens.next();
                break;
            }
        }
        palette.push((key, parse_xpm_color(color?)?));
    }
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for row in &strings[1 + colors as usize..1 + colors as usize + height as usize] {
        let bytes = row.as_bytes();
        if bytes.len() < width as usize * chars {
            return None;
        }
        for x in 0..width as usize {
            let key = &row[x * chars..(x + 1) * chars];
            let (_, pixel) = palette.iter().find(|(entry, _)| *entry == key)?;
            rgba.extend_from_slice(pixel);
        }
    }
    Some(ArtBitmap {
        width,
        height,
        rgba,
    })
}

fn parse_xpm_color(color: &str) -> Option<[u8; 4]> {
    if color.eq_ignore_ascii_case("none") {
        return Some([0, 0, 0, 0]);
    }
    if let Some(hex) = color.strip_prefix('#') {
        if hex.is_empty() || hex.len() % 3 != 0 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let per = hex.len() / 3;
        let channel = |index: usize| -> Option<u8> {
            let value = u32::from_str_radix(&hex[index * per..(index + 1) * per], 16).ok()?;
            let max = (1u32 << (per * 4)) - 1;
            Some((value * 255 / max) as u8)
        };
        return Some([channel(0)?, channel(1)?, channel(2)?, 255]);
    }
    // X11 names present in the embedded icons.
    let gray = |percent: u32| {
        let value = (percent * 255 / 100) as u8;
        [value, value, value, 255]
    };
    match color.to_ascii_lowercase().as_str() {
        "black" => Some([0, 0, 0, 255]),
        "white" => Some([255, 255, 255, 255]),
        "magenta" => Some([255, 0, 255, 255]),
        "dimgray" | "dimgrey" => Some([105, 105, 105, 255]),
        name => name
            .strip_prefix("gray")
            .or_else(|| name.strip_prefix("grey"))
            .and_then(|percent| percent.parse::<u32>().ok())
            .filter(|percent| *percent <= 100)
            .map(gray),
    }
}

/// The `sprites.h` editor-sprite ids: a negative id space starting
/// at -1000, in declaration order, ending at `EDITOR_SPRITE_LAST`
/// (one past the last real sprite).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum EditorSprite {
    SelectionMarker = -1000,
    BrushCd1x1,
    BrushCd3x3,
    BrushCd5x5,
    BrushCd7x7,
    BrushCd9x9,
    BrushCd15x15,
    BrushCd19x19,
    BrushSd1x1,
    BrushSd3x3,
    BrushSd5x5,
    BrushSd7x7,
    BrushSd9x9,
    BrushSd15x15,
    BrushSd19x19,
    OptionalBorderTool,
    Eraser,
    PzTool,
    PvpzTool,
    NologTool,
    NopvpTool,
    DoorNormal,
    DoorLocked,
    DoorMagic,
    DoorQuest,
    WindowNormal,
    WindowHatch,
    SelectionGem,
    DrawingGem,
    Monsters,
    Npcs,
    HouseExit,
    PickupableItem,
    MoveableItem,
    PickupableMoveableItem,
    AvoidableItem,
}

/// `EDITOR_SPRITE_LAST`: one past `EDITOR_SPRITE_AVOIDABLE_ITEM`.
pub const EDITOR_SPRITE_LAST: i32 = EditorSprite::AvoidableItem as i32 + 1;

impl EditorSprite {
    pub const ALL: [Self; 36] = [
        Self::SelectionMarker,
        Self::BrushCd1x1,
        Self::BrushCd3x3,
        Self::BrushCd5x5,
        Self::BrushCd7x7,
        Self::BrushCd9x9,
        Self::BrushCd15x15,
        Self::BrushCd19x19,
        Self::BrushSd1x1,
        Self::BrushSd3x3,
        Self::BrushSd5x5,
        Self::BrushSd7x7,
        Self::BrushSd9x9,
        Self::BrushSd15x15,
        Self::BrushSd19x19,
        Self::OptionalBorderTool,
        Self::Eraser,
        Self::PzTool,
        Self::PvpzTool,
        Self::NologTool,
        Self::NopvpTool,
        Self::DoorNormal,
        Self::DoorLocked,
        Self::DoorMagic,
        Self::DoorQuest,
        Self::WindowNormal,
        Self::WindowHatch,
        Self::SelectionGem,
        Self::DrawingGem,
        Self::Monsters,
        Self::Npcs,
        Self::HouseExit,
        Self::PickupableItem,
        Self::MoveableItem,
        Self::PickupableMoveableItem,
        Self::AvoidableItem,
    ];

    pub fn id(self) -> i32 {
        self as i32
    }

    pub fn from_id(id: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|sprite| sprite.id() == id)
    }

    /// The original enumerator name.
    pub fn name(self) -> &'static str {
        match self {
            Self::SelectionMarker => "EDITOR_SPRITE_SELECTION_MARKER",
            Self::BrushCd1x1 => "EDITOR_SPRITE_BRUSH_CD_1x1",
            Self::BrushCd3x3 => "EDITOR_SPRITE_BRUSH_CD_3x3",
            Self::BrushCd5x5 => "EDITOR_SPRITE_BRUSH_CD_5x5",
            Self::BrushCd7x7 => "EDITOR_SPRITE_BRUSH_CD_7x7",
            Self::BrushCd9x9 => "EDITOR_SPRITE_BRUSH_CD_9x9",
            Self::BrushCd15x15 => "EDITOR_SPRITE_BRUSH_CD_15x15",
            Self::BrushCd19x19 => "EDITOR_SPRITE_BRUSH_CD_19x19",
            Self::BrushSd1x1 => "EDITOR_SPRITE_BRUSH_SD_1x1",
            Self::BrushSd3x3 => "EDITOR_SPRITE_BRUSH_SD_3x3",
            Self::BrushSd5x5 => "EDITOR_SPRITE_BRUSH_SD_5x5",
            Self::BrushSd7x7 => "EDITOR_SPRITE_BRUSH_SD_7x7",
            Self::BrushSd9x9 => "EDITOR_SPRITE_BRUSH_SD_9x9",
            Self::BrushSd15x15 => "EDITOR_SPRITE_BRUSH_SD_15x15",
            Self::BrushSd19x19 => "EDITOR_SPRITE_BRUSH_SD_19x19",
            Self::OptionalBorderTool => "EDITOR_SPRITE_OPTIONAL_BORDER_TOOL",
            Self::Eraser => "EDITOR_SPRITE_ERASER",
            Self::PzTool => "EDITOR_SPRITE_PZ_TOOL",
            Self::PvpzTool => "EDITOR_SPRITE_PVPZ_TOOL",
            Self::NologTool => "EDITOR_SPRITE_NOLOG_TOOL",
            Self::NopvpTool => "EDITOR_SPRITE_NOPVP_TOOL",
            Self::DoorNormal => "EDITOR_SPRITE_DOOR_NORMAL",
            Self::DoorLocked => "EDITOR_SPRITE_DOOR_LOCKED",
            Self::DoorMagic => "EDITOR_SPRITE_DOOR_MAGIC",
            Self::DoorQuest => "EDITOR_SPRITE_DOOR_QUEST",
            Self::WindowNormal => "EDITOR_SPRITE_WINDOW_NORMAL",
            Self::WindowHatch => "EDITOR_SPRITE_WINDOW_HATCH",
            Self::SelectionGem => "EDITOR_SPRITE_SELECTION_GEM",
            Self::DrawingGem => "EDITOR_SPRITE_DRAWING_GEM",
            Self::Monsters => "EDITOR_SPRITE_MONSTERS",
            Self::Npcs => "EDITOR_SPRITE_NPCS",
            Self::HouseExit => "EDITOR_SPRITE_HOUSE_EXIT",
            Self::PickupableItem => "EDITOR_SPRITE_PICKUPABLE_ITEM",
            Self::MoveableItem => "EDITOR_SPRITE_MOVEABLE_ITEM",
            Self::PickupableMoveableItem => "EDITOR_SPRITE_PICKUPABLE_MOVEABLE_ITEM",
            Self::AvoidableItem => "EDITOR_SPRITE_AVOIDABLE_ITEM",
        }
    }

    /// The art id `GraphicManager::loadEditorSprites` builds this
    /// sprite from via `GameSprite::createFromBitmap`, for the seven
    /// indicator sprites; the rest come from `pngfiles` PNGs (or,
    /// for the selection marker, the checkerboard below).
    pub fn art_id(self) -> Option<&'static str> {
        match self {
            Self::Monsters => Some(art_id::ART_MONSTERS),
            Self::Npcs => Some(art_id::ART_NPCS),
            Self::HouseExit => Some(art_id::ART_HOUSE_EXIT),
            Self::PickupableItem => Some(art_id::ART_PICKUPABLE),
            Self::MoveableItem => Some(art_id::ART_MOVEABLE),
            Self::PickupableMoveableItem => Some(art_id::ART_PICKUPABLE_MOVEABLE),
            Self::AvoidableItem => Some(art_id::ART_AVOIDABLE),
            _ => None,
        }
    }

    /// The bitmap for sprites backed by the art provider
    /// (`wxART_OTHER` branch), `None` for the `pngfiles` ones.
    /// `EditorSprite::bitmap` (in `crate::png_files`) resolves
    /// every sprite.
    pub fn art_bitmap(self) -> Option<ArtBitmap> {
        let mut bitmap = ArtProvider::bitmap(self.art_id()?, ArtClient::Other)?;
        // EditorImage::createGLTexture: magenta (255, 0, 255) is
        // the transparency key, whatever alpha the bitmap carries.
        for pixel in bitmap.rgba.chunks_exact_mut(4) {
            if pixel[0] == 0xFF && pixel[1] == 0x00 && pixel[2] == 0xFF {
                pixel[3] = 0;
            }
        }
        Some(bitmap)
    }
}

/// `selection_marker_xpm16x16` / `selection_marker_xpm32x32`: navy
/// (`#000080`) checkerboard on transparency. `size` picks the 16 or
/// 32 variant like `EditorSprite`'s small/large bitmaps; any other
/// size returns `None`.
pub fn selection_marker_bitmap(size: u32) -> Option<ArtBitmap> {
    if size != 16 && size != 32 {
        return None;
    }
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            // Row 0 is " . . .": navy on odd x; rows alternate.
            if (x + y) % 2 == 1 {
                rgba.extend_from_slice(&[0, 0, 128, 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    Some(ArtBitmap {
        width: size,
        height: size,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_art_id_decodes_at_its_native_size() {
        let mut toolbar = 0;
        let mut list = 0;
        let mut other = 0;
        for (client, id) in ArtProvider::ids() {
            let bitmap = ArtProvider::bitmap(id, client).expect(id);
            // Toolbar/list icons are 16x16, the indicator icons 32x32.
            let expected = if client == ArtClient::Other { 32 } else { 16 };
            assert_eq!((bitmap.width, bitmap.height), (expected, expected), "{id}");
            assert_eq!(bitmap.rgba.len(), (expected * expected * 4) as usize);
            assert!(
                bitmap.rgba.chunks(4).any(|pixel| pixel[3] == 255),
                "{id} has no opaque pixel"
            );
            match client {
                ArtClient::Toolbar => toolbar += 1,
                ArtClient::List => list += 1,
                ArtClient::Other => other += 1,
            }
        }
        assert_eq!((toolbar, list, other), (24, 15, 7));
    }

    #[test]
    fn wrong_client_and_unknown_id_are_null_bitmap() {
        // Known id, wrong branch.
        assert!(ArtProvider::bitmap(art_id::ART_MOVE, ArtClient::Toolbar).is_none());
        assert!(ArtProvider::bitmap(art_id::ART_CIRCULAR, ArtClient::List).is_none());
        assert!(ArtProvider::bitmap(art_id::ART_MONSTERS, ArtClient::Toolbar).is_none());
        // Unknown id and a client with no branch.
        assert!(ArtProvider::create_bitmap("ART_NOPE", "wxART_TOOLBAR").is_none());
        assert!(ArtProvider::create_bitmap(art_id::ART_MOVE, "wxART_MENU").is_none());
        assert!(ArtProvider::create_bitmap(art_id::ART_MOVE, "wxART_LIST").is_some());
        // The correctly-spelled variant is not an id (typo preserved).
        assert!(ArtProvider::bitmap("ART_NOLOGOUT_BRUSH", ArtClient::Toolbar).is_none());
        assert!(ArtProvider::bitmap(art_id::ART_NOLOOUT_BRUSH, ArtClient::Toolbar).is_some());
    }

    #[test]
    fn circular_and_rectangular_alias_the_4_bitmap() {
        assert_eq!(
            ArtProvider::bitmap(art_id::ART_CIRCULAR, ArtClient::Toolbar),
            ArtProvider::bitmap(art_id::ART_CIRCULAR_4, ArtClient::Toolbar)
        );
        assert_eq!(
            ArtProvider::bitmap(art_id::ART_RECTANGULAR, ArtClient::Toolbar),
            ArtProvider::bitmap(art_id::ART_RECTANGULAR_4, ArtClient::Toolbar)
        );
        assert_ne!(
            ArtProvider::bitmap(art_id::ART_CIRCULAR_1, ArtClient::Toolbar),
            ArtProvider::bitmap(art_id::ART_CIRCULAR_4, ArtClient::Toolbar)
        );
    }

    #[test]
    fn xpm_decoder_handles_named_and_short_hex_colors() {
        let xpm = "/* XPM */\nstatic const char *t[] = {\n\"2 2 3 1\",\n\
                   \"  c None\",\n\". c #f00\",\n\"x c DimGray\",\n\" .\",\n\"x \"\n};";
        let bitmap = decode_xpm(xpm).unwrap();
        assert_eq!(bitmap.pixel(0, 0), Some([0, 0, 0, 0]));
        assert_eq!(bitmap.pixel(1, 0), Some([255, 0, 0, 255]));
        assert_eq!(bitmap.pixel(0, 1), Some([105, 105, 105, 255]));
        assert_eq!(bitmap.pixel(2, 0), None);
        assert!(decode_xpm("not an xpm").is_none());
        assert!(decode_xpm("\"1 1 1 1\",\n\"  c #12\",\n\" \"").is_none());
    }

    #[test]
    fn editor_sprite_ids_run_from_minus_1000() {
        assert_eq!(EditorSprite::SelectionMarker.id(), -1000);
        assert_eq!(EditorSprite::BrushCd1x1.id(), -999);
        assert_eq!(EditorSprite::AvoidableItem.id(), -965);
        assert_eq!(EDITOR_SPRITE_LAST, -964);
        for sprite in EditorSprite::ALL {
            assert_eq!(EditorSprite::from_id(sprite.id()), Some(sprite));
            assert!(sprite.name().starts_with("EDITOR_SPRITE_"));
        }
        assert_eq!(EditorSprite::from_id(EDITOR_SPRITE_LAST), None);
        assert_eq!(EditorSprite::from_id(0), None);
    }

    #[test]
    fn indicator_sprites_come_from_the_art_provider() {
        for sprite in EditorSprite::ALL {
            match sprite.art_id() {
                Some(id) => {
                    let bitmap = sprite
                        .art_bitmap()
                        .unwrap_or_else(|| panic!("{}", sprite.name()));
                    assert_eq!((bitmap.width, bitmap.height), (32, 32), "{id}");
                }
                None => assert!(sprite.art_bitmap().is_none()),
            }
        }
        // Same pixels as the art provider, except magenta is the
        // transparency key (EditorImage::createGLTexture).
        let mut expected = ArtProvider::bitmap(art_id::ART_MONSTERS, ArtClient::Other).unwrap();
        for pixel in expected.rgba.chunks_exact_mut(4) {
            if pixel[0] == 0xFF && pixel[1] == 0x00 && pixel[2] == 0xFF {
                pixel[3] = 0;
            }
        }
        assert_eq!(EditorSprite::Monsters.art_bitmap(), Some(expected));
    }

    #[test]
    fn selection_marker_is_a_navy_checkerboard() {
        for size in [16, 32] {
            let bitmap = selection_marker_bitmap(size).unwrap();
            assert_eq!(bitmap.pixel(0, 0), Some([0, 0, 0, 0]));
            assert_eq!(bitmap.pixel(1, 0), Some([0, 0, 128, 255]));
            assert_eq!(bitmap.pixel(0, 1), Some([0, 0, 128, 255]));
            assert_eq!(bitmap.pixel(1, 1), Some([0, 0, 0, 0]));
            let navy = bitmap
                .rgba
                .chunks(4)
                .filter(|pixel| **pixel == [0, 0, 128, 255])
                .count();
            assert_eq!(navy, (size * size / 2) as usize);
        }
        assert!(selection_marker_bitmap(24).is_none());
    }

    #[test]
    fn gl_compat_constants() {
        assert_eq!(GL_CLAMP_TO_EDGE, 0x812F);
        assert_eq!(GL_BGRA, 0x80E1);
    }
}
