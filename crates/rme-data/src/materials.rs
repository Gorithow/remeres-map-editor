//! Materials database: brushes, borders and tilesets from `data/materials`,
//! following `<include>` chains like the C++ materials loader.
//!
//! Brush definitions merge by name, as in the original: a bare
//! `<brush name="ice" type="ground"/>` forward declaration and the full
//! definition later in the file are one brush, and redefinitions append
//! items/borders/friends (`<clear_borders/>`/`<clear_friends/>` reset
//! them). Ground-brush semantics (borders, friends/enemies, optional
//! border, specific cases) and wall-brush semantics (pieces per
//! alignment, doors/windows, railing, redirect friend) are parsed
//! fully, as are carpet/table pieces and doodad alternatives
//! (single/composite objects). (`<alternate>` blocks inside wall
//! brushes are ignored, as `WallBrush::load` ignores them; they only
//! mean something to the doodad brush and the SQLite materials
//! inspector.)

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::creatures::CreatureDatabase;
use crate::items::ItemDatabase;
use crate::{parse_xml, Result, XmlElement};

/// Border piece alignment (`BorderType` 0..=12 in `brush_enums.h`; the
/// same values are reused for carpets, walls and tables with different
/// meanings, which get their own types when those brushes land).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum BorderAlignment {
    #[default]
    None = 0,
    North = 1,
    East = 2,
    South = 3,
    West = 4,
    NorthwestCorner = 5,
    NortheastCorner = 6,
    SouthwestCorner = 7,
    SoutheastCorner = 8,
    NorthwestDiagonal = 9,
    NortheastDiagonal = 10,
    SoutheastDiagonal = 11,
    SouthwestDiagonal = 12,
}

impl BorderAlignment {
    pub fn from_edge(edge: &str) -> Self {
        match edge {
            "n" => Self::North,
            "e" => Self::East,
            "s" => Self::South,
            "w" => Self::West,
            "cnw" => Self::NorthwestCorner,
            "cne" => Self::NortheastCorner,
            "csw" => Self::SouthwestCorner,
            "cse" => Self::SoutheastCorner,
            "dnw" => Self::NorthwestDiagonal,
            "dne" => Self::NortheastDiagonal,
            "dsw" => Self::SouthwestDiagonal,
            "dse" => Self::SoutheastDiagonal,
            _ => Self::None,
        }
    }

    pub fn from_value(value: u8) -> Self {
        match value {
            1 => Self::North,
            2 => Self::East,
            3 => Self::South,
            4 => Self::West,
            5 => Self::NorthwestCorner,
            6 => Self::NortheastCorner,
            7 => Self::SouthwestCorner,
            8 => Self::SoutheastCorner,
            9 => Self::NorthwestDiagonal,
            10 => Self::NortheastDiagonal,
            11 => Self::SoutheastDiagonal,
            12 => Self::SouthwestDiagonal,
            _ => Self::None,
        }
    }
}

/// Wall piece alignment (`BorderType` wall values 0..=16 in
/// `brush_enums.h`). The numeric value is also the index into the
/// original's `wall_items[17]` / `door_items[17]` arrays, and the
/// full/half neighbour-mask tables in `brush_tables.cpp` produce these.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum WallAlignment {
    #[default]
    Pole = 0,
    SouthEnd = 1,
    EastEnd = 2,
    NorthwestDiagonal = 3,
    WestEnd = 4,
    NortheastDiagonal = 5,
    Horizontal = 6,
    SouthT = 7,
    NorthEnd = 8,
    Vertical = 9,
    SouthwestDiagonal = 10,
    EastT = 11,
    SoutheastDiagonal = 12,
    WestT = 13,
    NorthT = 14,
    Intersection = 15,
    Untouchable = 16,
}

impl WallAlignment {
    pub const ALL: [WallAlignment; 17] = [
        Self::Pole,
        Self::SouthEnd,
        Self::EastEnd,
        Self::NorthwestDiagonal,
        Self::WestEnd,
        Self::NortheastDiagonal,
        Self::Horizontal,
        Self::SouthT,
        Self::NorthEnd,
        Self::Vertical,
        Self::SouthwestDiagonal,
        Self::EastT,
        Self::SoutheastDiagonal,
        Self::WestT,
        Self::NorthT,
        Self::Intersection,
        Self::Untouchable,
    ];

    pub fn from_value(value: u8) -> Self {
        Self::ALL
            .get(usize::from(value))
            .copied()
            .unwrap_or_default()
    }

    /// The `<wall type="…">` names `WallBrush::load` accepts (`corner`
    /// is the northwest diagonal, the only corner shape basic walls
    /// define). Unknown names are a load warning in the original.
    pub fn from_wall_type(name: &str) -> Option<Self> {
        Some(match name {
            "pole" => Self::Pole,
            "south end" => Self::SouthEnd,
            "east end" => Self::EastEnd,
            "corner" | "northwest diagonal" => Self::NorthwestDiagonal,
            "west end" => Self::WestEnd,
            "northeast diagonal" => Self::NortheastDiagonal,
            "horizontal" => Self::Horizontal,
            "south T" => Self::SouthT,
            "north end" => Self::NorthEnd,
            "vertical" => Self::Vertical,
            "southwest diagonal" => Self::SouthwestDiagonal,
            "east T" => Self::EastT,
            "southeast diagonal" => Self::SoutheastDiagonal,
            "west T" => Self::WestT,
            "north T" => Self::NorthT,
            "intersection" => Self::Intersection,
            "untouchable" => Self::Untouchable,
            _ => return None,
        })
    }
}

/// What a `<door>` entry in a wall brush is (`DoorType` in
/// `brush_enums.h`). `any door` / `any window` / `any` in the XML expand
/// to several entries with the same item id, as in the original loader.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DoorKind {
    #[default]
    Undefined,
    Archway,
    Normal,
    Locked,
    Quest,
    Magic,
    Window,
    HatchWindow,
}

impl DoorKind {
    pub fn is_window(self) -> bool {
        matches!(self, Self::Window | Self::HatchWindow)
    }
}

/// Carpet piece alignment (`BorderType` 1..=13 in `brush_enums.h`: the
/// border alignments plus `CARPET_CENTER`). Index into the original's
/// `carpet_items[14]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum CarpetAlignment {
    #[default]
    None = 0,
    North = 1,
    East = 2,
    South = 3,
    West = 4,
    NorthwestCorner = 5,
    NortheastCorner = 6,
    SouthwestCorner = 7,
    SoutheastCorner = 8,
    NorthwestDiagonal = 9,
    NortheastDiagonal = 10,
    SoutheastDiagonal = 11,
    SouthwestDiagonal = 12,
    Center = 13,
}

impl CarpetAlignment {
    pub const ALL: [CarpetAlignment; 14] = [
        Self::None,
        Self::North,
        Self::East,
        Self::South,
        Self::West,
        Self::NorthwestCorner,
        Self::NortheastCorner,
        Self::SouthwestCorner,
        Self::SoutheastCorner,
        Self::NorthwestDiagonal,
        Self::NortheastDiagonal,
        Self::SoutheastDiagonal,
        Self::SouthwestDiagonal,
        Self::Center,
    ];

    pub fn from_value(value: u8) -> Self {
        Self::ALL
            .get(usize::from(value))
            .copied()
            .unwrap_or_default()
    }

    /// The `<carpet align="…">` names `CarpetBrush::load` accepts: the
    /// border edge names plus `center`. Unknown names are a load
    /// warning in the original.
    pub fn from_align(name: &str) -> Option<Self> {
        if name == "center" {
            return Some(Self::Center);
        }
        match BorderAlignment::from_edge(name) {
            BorderAlignment::None => None,
            edge => Some(Self::from_value(edge as u8)),
        }
    }
}

/// Table piece alignment (`BorderType` table values 0..=6 in
/// `brush_enums.h`). Index into the original's `table_items[7]`; note
/// `draw` seeds from index 0 (the north end).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum TableAlignment {
    #[default]
    NorthEnd = 0,
    SouthEnd = 1,
    EastEnd = 2,
    WestEnd = 3,
    Horizontal = 4,
    Vertical = 5,
    Alone = 6,
}

impl TableAlignment {
    pub const ALL: [TableAlignment; 7] = [
        Self::NorthEnd,
        Self::SouthEnd,
        Self::EastEnd,
        Self::WestEnd,
        Self::Horizontal,
        Self::Vertical,
        Self::Alone,
    ];

    pub fn from_value(value: u8) -> Self {
        Self::ALL
            .get(usize::from(value))
            .copied()
            .unwrap_or_default()
    }

    /// The `<table align="…">` names `TableBrush::load` accepts.
    pub fn from_align(name: &str) -> Option<Self> {
        Some(match name {
            "north" => Self::NorthEnd,
            "south" => Self::SouthEnd,
            "east" => Self::EastEnd,
            "west" => Self::WestEnd,
            "horizontal" => Self::Horizontal,
            "vertical" => Self::Vertical,
            "alone" => Self::Alone,
            _ => return None,
        })
    }
}

/// Neighbour bit of the eight tiles around a centre (`TileAlignement`
/// `TILE_*` in `brush_enums.h`, spelling as in the original). The bit
/// order is the `doBorders` neighbour order (NW, N, NE, W, E, SW, S,
/// SE), so a mask built from these indexes `GroundBrush::border_types`
/// directly. Combinations are plain `u32` masks, as in the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u16)]
pub enum TileAlignment {
    Northwest = 1,
    North = 2,
    Northeast = 4,
    West = 8,
    East = 16,
    Southwest = 32,
    South = 64,
    Southeast = 128,
}

impl TileAlignment {
    /// All eight neighbours in `doBorders` order; index `i` is the
    /// neighbour at offset `(-1 + i % 3, -1 + i / 3)` skipping centre
    /// in the original's scan (NW, N, NE, W, E, SW, S, SE).
    pub const ALL: [TileAlignment; 8] = [
        Self::Northwest,
        Self::North,
        Self::Northeast,
        Self::West,
        Self::East,
        Self::Southwest,
        Self::South,
        Self::Southeast,
    ];

    /// This neighbour's bit in a `border_types` mask.
    pub const fn mask(self) -> u32 {
        self as u32
    }
}

/// Neighbour bit of the four orthogonal tiles around a wall
/// (`TileAlignement` `WALLTILE_*` in `brush_enums.h`). Note the order
/// differs from [`TileAlignment`]: north, west, east, south — the
/// order `doWalls` fills its `neighbours[4]`, indexing
/// `WallBrush::full_border_types` / `half_border_types`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum WallTileAlignment {
    North = 1,
    West = 2,
    East = 4,
    South = 8,
}

impl WallTileAlignment {
    pub const ALL: [WallTileAlignment; 4] = [Self::North, Self::West, Self::East, Self::South];

    /// This neighbour's bit in a wall neighbour mask.
    pub const fn mask(self) -> usize {
        self as usize
    }
}

/// One `<door>` entry of a wall brush, already expanded from
/// `any`/`any door`/`any window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallDoor {
    pub alignment: WallAlignment,
    pub kind: DoorKind,
    pub id: u32,
    /// `open="…"`; windows without the attribute count as open, as in
    /// the original loader.
    pub open: bool,
    /// `hate="true"`: neighbouring walls of the same brush do not
    /// connect to this piece (`wall_hate_me`).
    pub hate: bool,
}

/// One item-type stamp `WallBrush::load` performs, in load order:
/// every `<item>`/`<door>` entry restamps the type's brush and
/// alignment, and a door entry also `isBrushDoor`/`isOpen`/
/// `wall_hate_me`. Kept separately because `wall_items`/`wall_doors`
/// lose the interleaving, and the last stamp wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallStamp {
    pub id: u32,
    pub alignment: WallAlignment,
    /// `Some((kind, open))` for a door entry (kind `Undefined` for
    /// an unknown door type, which still stamps).
    pub door: Option<(DoorKind, bool)>,
    pub hate: bool,
}

/// One weighted piece of a ground/wall/carpet/table brush. Chance is
/// signed, as in the original (`int` in every brush's `load`): a
/// negative chance lowers the alignment total and shifts the pick
/// scan, it is not clamped to 0.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrushItem {
    pub id: u32,
    pub chance: i32,
}

/// One item of a doodad brush (`Item::Create(xml)` plus its chance):
/// `count` is the `count`/`subtype` attribute, default 1. Chance is
/// signed, as in the original (`int`); composite-tile items carry no
/// chance of their own and store 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DoodadItem {
    pub id: u32,
    pub count: u32,
    pub chance: i32,
}

/// One `<tile>` of a doodad composite: items placed at a relative
/// offset from the brush position.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadCompositeTile {
    pub offset: (i32, i32, i32),
    pub items: Vec<DoodadItem>,
}

/// One `<composite>` of a doodad alternative. `chance` is the raw
/// attribute; the original stores the running cumulative chance in
/// each block, which is equivalent for weighted picking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadComposite {
    pub chance: i32,
    pub tiles: Vec<DoodadCompositeTile>,
}

/// One `<alternate>` block of a doodad brush
/// (`DoodadBrush::AlternativeBlock`); top-level `<item>`/`<composite>`
/// children of the brush itself land in the last alternative, exactly
/// as `DoodadBrush::load` appends them there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadAlternative {
    pub single_items: Vec<DoodadItem>,
    pub composite_items: Vec<DoodadComposite>,
}

impl DoodadAlternative {
    pub fn single_chance(&self) -> i32 {
        // The original accumulates into a plain `int`.
        self.single_items
            .iter()
            .fold(0i32, |total, item| total.wrapping_add(item.chance))
    }

    pub fn composite_chance(&self) -> i32 {
        self.composite_items
            .iter()
            .fold(0i32, |total, item| total.wrapping_add(item.chance))
    }

    pub fn total_chance(&self) -> i32 {
        self.single_chance().wrapping_add(self.composite_chance())
    }

    /// `AlternativeBlock::ownsItem`.
    pub fn owns_item(&self, id: u32) -> bool {
        self.single_items.iter().any(|item| item.id == id)
            || self.composite_items.iter().any(|composite| {
                composite
                    .tiles
                    .iter()
                    .any(|tile| tile.items.iter().any(|item| item.id == id))
            })
    }
}

/// Which neighbouring brush a border block applies against
/// (`to="all"` / `to="none"` / `to="<brush name>"`; absent means all).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum BorderTarget {
    #[default]
    All,
    None,
    Brush(String),
}

/// A reference to an autoborder: a top-level `<border id="…">` definition,
/// or an inline definition inside a brush (`ground_equivalent="…"` with
/// `<borderitem>` children).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoBorderRef {
    Id(u32),
    Inline(BorderDef),
}

/// One item a specific case looks for on the tile. Border references are
/// resolved against the borders table by the brush engine, because the
/// referenced border may be defined after the brush in include order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecificMatch {
    Item(u32),
    Border {
        id: u32,
        edge: BorderAlignment,
    },
    /// `match_group`: also sets the case's group/alignment in the original.
    Group {
        group: u32,
        edge: BorderAlignment,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecificReplace {
    Item(u32),
    Border { id: u32, edge: BorderAlignment },
}

/// A `<specific>` case inside a border block: when every condition
/// matches a border item on the tile, replace one border item (or delete
/// the matching ones). Mirrors `GroundBrush::SpecificCaseBlock`, except
/// the original loader never actually registers the cases it parses
/// (missing `push_back`), so they are dead there; we keep them, as the
/// materials data clearly intends them to apply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpecificCase {
    pub matches: Vec<SpecificMatch>,
    pub match_group: u32,
    pub group_match_alignment: BorderAlignment,
    pub to_replace: Option<SpecificReplace>,
    pub with_id: u32,
    pub delete_all: bool,
}

/// One `<border>` block of a ground brush (`GroundBrush::BorderBlock`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrushBorder {
    /// `align="outer"` (border drawn on the neighbour) vs `"inner"`
    /// (drawn on this tile). Unknown/missing values count as outer,
    /// matching the original loader's else branch.
    pub outer: bool,
    pub to: BorderTarget,
    /// `super="true"`; parsed by the original but never consulted.
    pub super_: bool,
    /// `None` for `id="0"`: a block that suppresses borders.
    pub autoborder: Option<AutoBorderRef>,
    pub specific_cases: Vec<SpecificCase>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrushDef {
    pub name: String,
    pub kind: String,
    pub look_id: Option<u32>,
    pub z_order: Option<i32>,
    pub items: Vec<BrushItem>,
    pub borders: Vec<BrushBorder>,
    /// Sticky `hasOuter/Inner/ZilchBorder` flags: the loader sets
    /// them per accepted border block and `<clear_borders/>` does
    /// not reset them.
    pub sticky_border_flags: (bool, bool, bool, bool),
    /// Friend (or, when `hate_friends`, enemy) brush names; `"all"` is
    /// the wildcard, as in the original.
    pub friends: Vec<String>,
    pub hate_friends: bool,
    /// `<optional>` mountain/gravel border.
    pub optional_border: Option<AutoBorderRef>,
    /// `solo_optional`: only the optional border, no normal border.
    pub solo_optional: bool,
    /// `randomize` (default true; forced false when total chance is 0).
    pub randomize: bool,
    /// Wall pieces by alignment, in definition order (`<wall><item>`);
    /// chance-0 pieces are backwards-compatibility ids that are never
    /// picked but still classify the item as this wall.
    pub wall_items: Vec<(WallAlignment, BrushItem)>,
    /// Door/window pieces by alignment (`<wall><door>`), expanded.
    pub wall_doors: Vec<WallDoor>,
    /// Item-type stamps in load order (see [`WallStamp`]).
    pub wall_stamps: Vec<WallStamp>,
    /// `<railing name="…">`: the wall brush used as this wall's railing.
    pub railing: Option<String>,
    /// Every successfully resolved `<railing>` target in load order:
    /// a later railing overwrites `railing`, but the original never
    /// clears the earlier target's `railingOfWall` flag.
    pub railing_targets: Vec<String>,
    /// `<friend name="…" redirect="true"/>`: fall back to that wall
    /// brush for alignments this one has no piece for. At most one;
    /// later redirect links are a load warning, as in the original.
    pub redirect: Option<String>,
    /// Carpet pieces by alignment, in definition order (`<carpet>` with
    /// either an `id` attribute, chance 1, or `<item>` children). The
    /// bool marks the local-id form: `CarpetBrush::load` resets the
    /// alignment's total chance to 1 for it (instead of adding) and
    /// aborts the whole brush load when its id is unknown or already
    /// claimed, where `<item>` children only skip the one item.
    pub carpet_items: Vec<(CarpetAlignment, BrushItem, bool)>,
    /// Table pieces by alignment, in definition order (`<table><item>`).
    pub table_items: Vec<(TableAlignment, BrushItem)>,
    /// `server_lookid`: the original resolves it to the client id via
    /// the item database, which the materials loader does not have;
    /// the raw server id is kept instead of overwriting `look_id`.
    pub server_look_id: Option<u32>,
    /// Doodad alternatives (`<alternate>` blocks plus top-level
    /// items/composites in the last one).
    pub doodad_alternatives: Vec<DoodadAlternative>,
    /// Doodad `thickness="low/ceiling"` scatter density.
    pub thickness: i32,
    pub thickness_ceiling: i32,
    /// Doodad flags: `draggable` (can smear), `on_blocking`,
    /// `on_duplicate`, `one_size`, `redo_borders`/`reborder`,
    /// `remove_optional_border`.
    pub draggable: bool,
    pub on_blocking: bool,
    pub on_duplicate: bool,
    pub one_size: bool,
    pub redo_borders: bool,
    pub remove_optional_border: bool,
    /// Full element of the latest definition, for brush kinds whose
    /// semantics are not ported yet.
    pub raw: XmlElement,
}

impl Default for BrushDef {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: String::new(),
            look_id: None,
            z_order: None,
            items: Vec::new(),
            borders: Vec::new(),
            sticky_border_flags: (false, false, false, false),
            friends: Vec::new(),
            hate_friends: false,
            optional_border: None,
            solo_optional: false,
            randomize: true,
            wall_items: Vec::new(),
            wall_doors: Vec::new(),
            wall_stamps: Vec::new(),
            railing: None,
            railing_targets: Vec::new(),
            redirect: None,
            carpet_items: Vec::new(),
            table_items: Vec::new(),
            server_look_id: None,
            doodad_alternatives: Vec::new(),
            thickness: 0,
            thickness_ceiling: 0,
            draggable: false,
            on_blocking: false,
            on_duplicate: false,
            one_size: false,
            redo_borders: false,
            remove_optional_border: false,
            raw: XmlElement::default(),
        }
    }
}

impl BrushDef {
    pub fn is_ground(&self) -> bool {
        self.kind.eq_ignore_ascii_case("ground") || self.kind.eq_ignore_ascii_case("border")
    }

    pub fn is_wall(&self) -> bool {
        self.kind.eq_ignore_ascii_case("wall") || self.is_wall_decoration()
    }

    pub fn is_carpet(&self) -> bool {
        self.kind.eq_ignore_ascii_case("carpet")
    }

    pub fn is_table(&self) -> bool {
        self.kind.eq_ignore_ascii_case("table")
    }

    pub fn is_doodad(&self) -> bool {
        self.kind.eq_ignore_ascii_case("doodad")
    }

    pub fn is_wall_decoration(&self) -> bool {
        self.kind.eq_ignore_ascii_case("wall decoration")
    }

    pub fn total_chance(&self) -> i64 {
        self.items.iter().map(|item| i64::from(item.chance)).sum()
    }

    /// Weighted-random ground item, as `GroundBrush::draw` picks: a roll
    /// in `1..=total_chance`, first item whose cumulative chance exceeds
    /// the roll; falling off the end (roll == total) yields the first
    /// item. `roll` is taken as given for determinism in tests; callers
    /// supply the randomness.
    pub fn pick_item(&self, roll: u32) -> Option<u32> {
        let mut cumulative: i64 = 0;
        for item in &self.items {
            cumulative += i64::from(item.chance);
            if i64::from(roll) < cumulative {
                return Some(item.id);
            }
        }
        self.items.first().map(|item| item.id)
    }

    /// `TerrainBrush::friendOf`: listed friends (or `all`) are friends
    /// unless this brush hates its list (enemy semantics), and vice versa.
    pub fn friend_of(&self, other_name: &str) -> bool {
        // Exact names: the original resolves the list through the
        // case-sensitive brush registry at load.
        let listed = self
            .friends
            .iter()
            .any(|name| name == "all" || name == other_name);
        listed != self.hate_friends
    }

    fn has_border(&self, outer: bool, zilch: bool) -> bool {
        self.borders
            .iter()
            .any(|border| border.outer == outer && (border.to == BorderTarget::None) == zilch)
    }

    pub fn has_outer_border(&self) -> bool {
        self.sticky_border_flags.0 || self.has_border(true, false) || self.optional_border.is_some()
    }

    pub fn has_inner_border(&self) -> bool {
        self.sticky_border_flags.1 || self.has_border(false, false)
    }

    pub fn has_outer_zilch_border(&self) -> bool {
        self.sticky_border_flags.2 || self.has_border(true, true) || self.optional_border.is_some()
    }

    pub fn has_inner_zilch_border(&self) -> bool {
        self.sticky_border_flags.3 || self.has_border(false, true)
    }
}

/// An autoborder definition (`AutoBorder`): item id per alignment.
/// Later `<borderitem>` entries for the same edge overwrite earlier ones
/// (border 5 in the original data relies on this for its diagonals).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BorderDef {
    pub id: u32,
    pub group: Option<u32>,
    /// `type="optional"`: its items are optional-border (gravel) items.
    pub optional: bool,
    /// Inline definitions only: the ground item these border pieces
    /// stand in for. (The original never flags the autoborder as a
    /// ground border, so the equivalent is recorded but unused there.)
    pub ground_equivalent: Option<u32>,
    pub items: Vec<(BorderAlignment, u32)>,
}

impl BorderDef {
    pub fn item_for(&self, alignment: BorderAlignment) -> Option<u32> {
        if alignment == BorderAlignment::None {
            return None;
        }
        self.items
            .iter()
            .rev()
            .find(|(edge, _)| *edge == alignment)
            .map(|(_, id)| *id)
            .filter(|id| *id != 0)
    }

    /// Item ids indexed by `BorderAlignment` value, 0 = none.
    pub fn tiles(&self) -> [u32; 13] {
        let mut tiles = [0; 13];
        for (edge, id) in &self.items {
            // An unknown edge registers the item as a border piece
            // but stores no tile (`AutoBorder::load`).
            if *edge != BorderAlignment::None {
                tiles[*edge as usize] = *id;
            }
        }
        tiles
    }
}

/// One entry of a tileset category (`TilesetCategory::brushlist`):
/// a named brush, or a raw item brush created from an `<item>` node
/// (ranges expand to one entry per id, as `loadBrush` expands them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TilesetEntry {
    Brush(String),
    Item(u16),
}

/// `TilesetCategoryType` (`tileset.h`), in the original's order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum TilesetCategoryType {
    #[default]
    Unknown = 0,
    Terrain = 1,
    Monster = 2,
    Npc = 3,
    Doodad = 4,
    Item = 5,
    Raw = 6,
    House = 7,
    Waypoint = 8,
    Zones = 9,
}

impl TilesetCategoryType {
    /// The palette label `TilesetWindow` shows for the four
    /// categories its choice offers; other categories have no
    /// palette label there.
    pub fn palette_label(self) -> Option<&'static str> {
        match self {
            TilesetCategoryType::Terrain => Some("Terrain"),
            TilesetCategoryType::Doodad => Some("Doodad"),
            TilesetCategoryType::Item => Some("Item"),
            TilesetCategoryType::Raw => Some("Raw"),
            _ => None,
        }
    }

    /// `TilesetCategory::isTrivial`: item/raw categories do not
    /// claim an item type's `doodad_brush` when `loadBrush` creates
    /// its raw brush; every other category does (first claim wins,
    /// a doodad brush definition overwrites whenever it loads).
    pub fn is_trivial(self) -> bool {
        matches!(self, TilesetCategoryType::Item | TilesetCategoryType::Raw)
    }

    /// The four palettes of the Move to Tileset dialog, in choice
    /// order (Raw preselected there).
    pub const MOVE_PALETTES: [TilesetCategoryType; 4] = [
        TilesetCategoryType::Terrain,
        TilesetCategoryType::Doodad,
        TilesetCategoryType::Item,
        TilesetCategoryType::Raw,
    ];
}

/// What `Materials::addToTileset` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddToTilesetOutcome {
    /// The item type does not exist: nothing was created or changed.
    UnknownItem,
    /// A metaitem: the tileset (and category) was created if needed,
    /// but no brush entry is added and the type flags stay untouched.
    MetaItem { created_tileset: bool },
    /// The raw brush entry was appended to the category (duplicates
    /// included, as the original pushes unconditionally).
    Added { created_tileset: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tileset {
    pub name: String,
    /// `Tileset::previousId`: the last existing item id a
    /// `loadBrush` item node expanded, truncated to `int16_t`
    /// (ids above 32767 wrap negative). Nothing in the original
    /// reads it, and it is uninitialized until the first item node;
    /// here 0 means none loaded yet, and ids are recorded without
    /// an item database to skip unknown types with.
    pub previous_id: i16,
    pub terrain_brushes: Vec<String>,
    pub doodad_brushes: Vec<String>,
    /// `(from_id, to_id)` item ranges from `<items>`/`<raw>`.
    pub item_ranges: Vec<(u32, u32)>,
    /// Ordered category entries for Export Tilesets
    /// (`ExportTilesetsWindow::OnClickOK`): the `*_and_raw` sections
    /// load into both their own category and raw, in node order,
    /// honouring `after`/`afteritem` insertion.
    pub terrain_entries: Vec<TilesetEntry>,
    pub doodad_entries: Vec<TilesetEntry>,
    pub item_entries: Vec<TilesetEntry>,
    pub raw_entries: Vec<TilesetEntry>,
    /// Creature type names from `<monsters>`/`<npcs>` sections
    /// (`Tileset::loadCategory`); resolved against the creature
    /// databases by the palette, unknown names warn there.
    pub monster_names: Vec<String>,
    pub npc_names: Vec<String>,
    /// Entries added at runtime to categories without an export
    /// section (monster/npc/house/waypoint/zones/unknown): the
    /// original creates the category and pushes the raw brush there,
    /// where no palette or export ever shows it.
    pub other_entries: Vec<(TilesetCategoryType, TilesetEntry)>,
}

impl Tileset {
    fn merge(&mut self, other: Tileset) {
        // A repeated tileset name loads into the same object, so a
        // later item node overwrites `previousId`.
        if other.previous_id != 0 {
            self.previous_id = other.previous_id;
        }
        self.terrain_brushes.extend(other.terrain_brushes);
        self.doodad_brushes.extend(other.doodad_brushes);
        self.item_ranges.extend(other.item_ranges);
        self.terrain_entries.extend(other.terrain_entries);
        self.doodad_entries.extend(other.doodad_entries);
        self.item_entries.extend(other.item_entries);
        self.raw_entries.extend(other.raw_entries);
        self.monster_names.extend(other.monster_names);
        self.npc_names.extend(other.npc_names);
        self.other_entries.extend(other.other_entries);
    }

    /// The ordered entries of one category (`TilesetCategory::brushlist`
    /// for the four exportable categories; runtime-only categories
    /// collect in `other_entries`).
    pub fn category_entries(&self, category: TilesetCategoryType) -> Vec<&TilesetEntry> {
        match category {
            TilesetCategoryType::Terrain => self.terrain_entries.iter().collect(),
            TilesetCategoryType::Doodad => self.doodad_entries.iter().collect(),
            TilesetCategoryType::Item => self.item_entries.iter().collect(),
            TilesetCategoryType::Raw => self.raw_entries.iter().collect(),
            other => self
                .other_entries
                .iter()
                .filter(|(kind, _)| *kind == other)
                .map(|(_, entry)| entry)
                .collect(),
        }
    }

    /// `Tileset::clear`: every category's brushlist empties, the
    /// categories themselves (and `previousId`) survive. The
    /// derived brush-name/item-range views clear with the entries
    /// they were derived from.
    pub fn clear(&mut self) {
        self.terrain_brushes.clear();
        self.doodad_brushes.clear();
        self.item_ranges.clear();
        self.terrain_entries.clear();
        self.doodad_entries.clear();
        self.item_entries.clear();
        self.raw_entries.clear();
        self.monster_names.clear();
        self.npc_names.clear();
        self.other_entries.clear();
    }

    /// `Tileset::containsBrush` over every category, by entry
    /// identity: a named brush entry or a raw item entry.
    /// Monster/NPC brushes live in `monster_names`/`npc_names`
    /// here, so use `contains_brush_name` for those.
    pub fn contains_entry(&self, entry: &TilesetEntry) -> bool {
        self.terrain_entries.contains(entry)
            || self.doodad_entries.contains(entry)
            || self.item_entries.contains(entry)
            || self.raw_entries.contains(entry)
            || self.other_entries.iter().any(|(_, other)| other == entry)
    }

    /// `containsBrush` by `Brush::getName`: named brush entries
    /// plus monster/NPC type names (their brushes' names). The
    /// original compares pointers, so a terrain brush and a
    /// monster sharing a name are distinct there and conflated
    /// here; raw brushes are `contains_item` (their name is
    /// `"{id} - {item name}"`, unknowable without the items).
    pub fn contains_brush_name(&self, name: &str) -> bool {
        self.contains_entry(&TilesetEntry::Brush(name.to_owned()))
            || self.monster_names.iter().any(|monster| monster == name)
            || self.npc_names.iter().any(|npc| npc == name)
    }

    /// `containsBrush` for an item's raw brush.
    pub fn contains_item(&self, item_id: u16) -> bool {
        self.contains_entry(&TilesetEntry::Item(item_id))
    }

    fn push_entry(&mut self, category: TilesetCategoryType, entry: TilesetEntry) {
        match category {
            TilesetCategoryType::Terrain => self.terrain_entries.push(entry),
            TilesetCategoryType::Doodad => self.doodad_entries.push(entry),
            TilesetCategoryType::Item => self.item_entries.push(entry),
            TilesetCategoryType::Raw => self.raw_entries.push(entry),
            other => self.other_entries.push((other, entry)),
        }
    }
}

/// pugixml attribute escaping for the tileset export.
fn escape_attribute(value: &str) -> String {
    // pugixml's attribute escaping, numeric entities included.
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
        .replace('\t', "&#09;")
}

/// One brush construction (or tileset brush reference) in the
/// order `Materials::loadMaterials` performed it, recorded so the
/// Lua `Brush.id` construction counter (`Brush::id_counter`,
/// `++id_counter` per construction) can be replayed: materials and
/// tileset brushes are constructed during the load, interleaved
/// with the includes, before `Brushes::init` adds the built-in
/// tools and `createOtherTileset`/`createNpcTileset` add the
/// remaining raw/monster/NPC brushes. A reference only flags the
/// brush visible when it already exists at that point
/// (`TilesetCategory::loadBrush` warns and drops unknown names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrushConstruction {
    /// `Brushes::unserializeBrush` created a brush of this exact
    /// `type` (a repeated name reuses the existing brush, an
    /// unknown or missing type creates none).
    Brush { name: String, kind: String },
    /// A tileset `<item id/fromid/toid>` node: a `RAWBrush` per
    /// existing item type in the range, first mention wins.
    RawRange { from: u32, to: u32 },
    /// A tileset `<monsters>` entry (`MonsterBrush` when the type
    /// is known, first mention wins).
    Monster(String),
    /// A tileset `<npcs>` entry (`NpcBrush`, as above).
    Npc(String),
    /// A tileset `<brush name>` reference: flags the first
    /// already-constructed brush of that name visible in palette.
    TilesetBrush(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MaterialsDatabase {
    pub metaitem_ids: Vec<u32>,
    pub brushes: Vec<BrushDef>,
    /// Brush constructions/references in load order; empty for a
    /// manually built database.
    pub brush_construction: Vec<BrushConstruction>,
    pub borders: Vec<BorderDef>,
    pub tilesets: Vec<Tileset>,
    pub files_loaded: usize,
    pub warnings: Vec<String>,
    /// `Materials::modified`: set by the tileset-editor dialogs via
    /// `modify()` (the exit query offers a tileset export when set;
    /// Move to Tileset notably does not set it).
    pub modified: bool,
}

impl MaterialsDatabase {
    /// Loads a materials file and everything it includes, recursively.
    pub fn load(path: &Path) -> Result<Self> {
        let mut database = MaterialsDatabase::default();
        let mut stack = HashSet::new();
        database.load_file(path, &mut stack, true)?;
        Ok(database)
    }

    /// `Materials::loadMaterials`: a missing/unparsable file or a
    /// root not named exactly `materials` warns and loads nothing
    /// (the top file's IO/parse error still propagates, where the
    /// original's caller continues with an empty database). A
    /// repeated `<include>` loads the file again, as in the
    /// original; only an include cycle is cut (the original
    /// recurses forever there).
    fn load_file(&mut self, path: &Path, stack: &mut HashSet<PathBuf>, top: bool) -> Result<bool> {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if !stack.insert(canonical.clone()) {
            return Ok(true);
        }
        let result = self.load_file_inner(path, stack, top);
        stack.remove(&canonical);
        result
    }

    fn load_file_inner(
        &mut self,
        path: &Path,
        stack: &mut HashSet<PathBuf>,
        top: bool,
    ) -> Result<bool> {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let root = match std::fs::read(path).and_then(|bytes| {
            parse_xml(&bytes).map_err(|error| std::io::Error::other(error.to_string()))
        }) {
            Ok(root) => root,
            Err(error) => {
                if top {
                    return Err(error.into());
                }
                self.warnings.push(format!(
                    "Could not open {file_name} (file not found or syntax error)"
                ));
                return Ok(false);
            }
        };
        if root.name != "materials" {
            self.warnings
                .push(format!("{file_name}: Invalid rootheader."));
            return Ok(false);
        }
        self.files_loaded += 1;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));

        for child in &root.children {
            match child.name.to_ascii_lowercase().as_str() {
                "include" => {
                    if let Some(file) = child.attr("file") {
                        // `wxFileName::SetPath` + `SetName`: the
                        // include name appended to the including
                        // file's directory, absolute or not.
                        let included = dir.join(file.trim_start_matches('/'));
                        if !self.load_file(&included, stack, false)? {
                            // The original's `subError` is never
                            // set, so the tail stays empty.
                            let name = included
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            self.warnings
                                .push(format!("Error while loading file \"{name}\": "));
                        }
                    }
                }
                "metaitem" => {
                    // `loadMetaItem`: exact `id` attribute,
                    // pugixml `as_uint` truncated to uint16.
                    if let Some(id) = child
                        .attributes
                        .iter()
                        .find(|(key, _)| key == "id")
                        .map(|(_, value)| parse_pugi_u16(value))
                    {
                        self.metaitem_ids.push(u32::from(id));
                    }
                }
                "brush" => self.load_brush(child),
                "border" => {
                    // `Brushes::unserializeBorder`: no id attribute,
                    // no border; a duplicate id keeps the first.
                    if child.attr("id").is_none() {
                        self.warnings
                            .push("Couldn't read border id node".to_owned());
                        continue;
                    }
                    let border = parse_border(child, false, &mut self.warnings);
                    if self.borders.iter().any(|existing| existing.id == border.id) {
                        self.warnings
                            .push(format!("Border ID {} already exists", border.id));
                    } else {
                        self.borders.push(border);
                    }
                }
                "tileset" => {
                    // `Materials::unserializeTileset`: no name
                    // attribute, no tileset (and no category loads).
                    if child.attr("name").is_none() {
                        self.warnings.push("Couldn't read tileset name".to_owned());
                        continue;
                    }
                    // Brushes `getBrush` could find at this point of
                    // the load, for `loadBrush`'s unknown-brush
                    // warning: constructed materials brushes plus
                    // monster/NPC brushes from earlier tilesets
                    // (raw brushes are named by item, unknowable
                    // here; this tileset's own creature sections
                    // extend the list as they load). The entry
                    // itself is kept either way; export/palette
                    // resolution drops unknown names.
                    let mut known_brushes: Vec<String> = self
                        .brush_construction
                        .iter()
                        .filter_map(|event| match event {
                            BrushConstruction::Brush { name, .. }
                            | BrushConstruction::Monster(name)
                            | BrushConstruction::Npc(name) => Some(name.clone()),
                            _ => None,
                        })
                        .collect();
                    self.record_tileset_construction(child);
                    // `Materials::unserializeTileset` merges a
                    // repeated name into the existing tileset.
                    let parsed = parse_tileset(child, &mut known_brushes, &mut self.warnings);
                    match self
                        .tilesets
                        .iter_mut()
                        .find(|tileset| tileset.name == parsed.name)
                    {
                        Some(existing) => existing.merge(parsed),
                        None => self.tilesets.push(parsed),
                    }
                }
                _ => {}
            }
        }
        Ok(true)
    }

    /// Record a tileset's brush constructions/references in
    /// `Tileset::loadCategory` order: a monsters/npcs section
    /// constructs its creature brushes first, then every section
    /// with a category runs `loadBrush` over its nodes (the
    /// `*_and_raw` sections twice, which constructs nothing the
    /// second time); an unknown section constructs nothing.
    fn record_tileset_construction(&mut self, element: &XmlElement) {
        for section in &element.children {
            let name = section.name.to_ascii_lowercase();
            match name.as_str() {
                "monsters" => {
                    for monster in section.children_named("monster") {
                        if let Some(monster) = monster.attr("name") {
                            self.brush_construction
                                .push(BrushConstruction::Monster(monster.to_owned()));
                        }
                    }
                }
                "npcs" => {
                    for npc in section.children_named("npc") {
                        if let Some(npc) = npc.attr("name") {
                            self.brush_construction
                                .push(BrushConstruction::Npc(npc.to_owned()));
                        }
                    }
                }
                "terrain" | "doodad" | "items" | "raw" | "terrain_and_raw" | "doodad_and_raw"
                | "items_and_raw" => {}
                _ => continue,
            }
            for node in &section.children {
                match node.name.to_ascii_lowercase().as_str() {
                    "brush" => {
                        if let Some(brush) = node.attr("name") {
                            self.brush_construction
                                .push(BrushConstruction::TilesetBrush(brush.to_owned()));
                        }
                    }
                    "item" => {
                        // `loadBrush` truncates the ids to uint16
                        // before expanding; a range starting at 0
                        // still constructs the raw brushes above it.
                        let from = u32::from(attr_u16_truncated(node, "id").unwrap_or_else(|| {
                            attr_u16_truncated(node, "fromid").unwrap_or_default()
                        }));
                        let to = if node.attr("id").is_some() {
                            from
                        } else {
                            u32::from(attr_u16_truncated(node, "toid").unwrap_or_default())
                                .max(from)
                        };
                        if to != 0 {
                            self.brush_construction
                                .push(BrushConstruction::RawRange { from, to });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// `Brushes::unserializeBrush`: a missing name or a reserved
    /// name (`all`/`none`) loads nothing; an already-registered
    /// name reuses that brush whatever this node's type says; a new
    /// name is constructed only for an exact known type (missing or
    /// unknown type constructs nothing, so a later node of the same
    /// name can still construct it fresh). A node with no children
    /// at all registers the brush without loading it (even its
    /// `lookid` is ignored); otherwise the load's warnings are
    /// reported under an `Errors while loading brush` header.
    fn load_brush(&mut self, element: &XmlElement) {
        let Some(name) = element.attr("name").map(str::to_owned) else {
            self.warnings.push("Brush node without name.".to_owned());
            return;
        };
        if name == "all" || name == "none" {
            self.warnings
                .push(format!("Using reserved brushname \"{name}\"."));
            return;
        }
        // Brushes `getBrush` could find before this node loads, for
        // friend/enemy/railing resolution: constructed materials
        // brushes (with their construction kind) plus monster/NPC
        // brushes from earlier tilesets. This brush itself is only
        // among them on a redefinition; on first definition it is
        // registered after `load`, so a self-friend does not resolve.
        let known: Vec<(String, String)> = self
            .brush_construction
            .iter()
            .filter_map(|event| match event {
                BrushConstruction::Brush { name, kind } => Some((name.clone(), kind.clone())),
                BrushConstruction::Monster(name) => Some((name.clone(), "monster".to_owned())),
                BrushConstruction::Npc(name) => Some((name.clone(), "npc".to_owned())),
                _ => None,
            })
            .collect();
        let index = match self.brushes.iter().position(|brush| brush.name == name) {
            Some(index) => index,
            None => {
                let Some(kind) = element.attr("type") else {
                    self.warnings.push("Couldn't read brush type".to_owned());
                    return;
                };
                if !matches!(
                    kind,
                    "border"
                        | "ground"
                        | "wall"
                        | "wall decoration"
                        | "carpet"
                        | "table"
                        | "doodad"
                ) {
                    self.warnings.push(format!("Unknown brush type {kind}"));
                    return;
                }
                self.brush_construction.push(BrushConstruction::Brush {
                    name: name.clone(),
                    kind: kind.to_owned(),
                });
                self.brushes.push(BrushDef {
                    name: name.clone(),
                    kind: kind.to_owned(),
                    ..BrushDef::default()
                });
                self.brushes.len() - 1
            }
        };
        if element.children.is_empty() && element.text.is_empty() {
            return;
        }
        let mut warnings = Vec::new();
        let border_ids: Vec<u32> = self.borders.iter().map(|border| border.id).collect();
        apply_brush(
            &mut self.brushes[index],
            element,
            &known,
            &border_ids,
            &mut warnings,
        );
        if !warnings.is_empty() {
            self.warnings
                .push(format!("Errors while loading brush \"{name}\""));
            self.warnings.extend(warnings);
        }
    }

    /// `ExportTilesetsWindow::OnClickOK`: the tilesets as a
    /// `<materials>` document in pugixml's default save shape
    /// (tab indent, no declaration). Tilesets iterate in name order
    /// (`TilesetContainer` is a `std::map`) and categories in the
    /// export's own `std::map` order — doodad, items, raw, terrain.
    /// A brush entry exports only when a brush of that exact name
    /// exists (`Brushes::getBrush` is exact; unknown names were
    /// dropped at load in the original — here they are dropped at
    /// export, so a brush defined after its tileset still counts,
    /// where the original would have dropped it). An item entry
    /// exports only when `item_exists` (the original's raw brush
    /// exists only for a known item type). `others_raw` is the
    /// synthetic Others raw list (`populateRawBrushes`); an Others
    /// tileset with nothing but raw entries is skipped, as in the
    /// original, and a tileset left with no category is removed.
    /// Monster/NPC categories are not exported.
    pub fn export_tilesets_xml(
        &self,
        item_exists: &dyn Fn(u32) -> bool,
        others_raw: &[u16],
    ) -> String {
        // Merge same-name tilesets (manually built databases may
        // carry duplicates the loader would have merged).
        let mut merged: std::collections::BTreeMap<String, Tileset> =
            std::collections::BTreeMap::new();
        for tileset in &self.tilesets {
            match merged.get_mut(&tileset.name) {
                Some(existing) => existing.merge(tileset.clone()),
                None => {
                    merged.insert(tileset.name.clone(), tileset.clone());
                }
            }
        }
        // The export runs after `createOtherTileset`, which clears
        // the XML Others tileset and refills only its raw category
        // from `populateRawBrushes`.
        let others = merged
            .entry("Others".to_owned())
            .or_insert_with(|| Tileset {
                name: "Others".to_owned(),
                ..Tileset::default()
            });
        others.clear();
        others
            .raw_entries
            .extend(others_raw.iter().map(|id| TilesetEntry::Item(*id)));
        let mut out = String::from("<materials>\n");
        for tileset in merged.values() {
            let categories: [(&str, &Vec<TilesetEntry>); 4] = [
                ("doodad", &tileset.doodad_entries),
                ("items", &tileset.item_entries),
                ("raw", &tileset.raw_entries),
                ("terrain", &tileset.terrain_entries),
            ];
            if tileset.name.eq_ignore_ascii_case("others")
                && categories
                    .iter()
                    .all(|(name, entries)| *name == "raw" || entries.is_empty())
            {
                continue;
            }
            let mut body = String::new();
            for (name, entries) in categories {
                if entries.is_empty() {
                    continue;
                }
                let mut lines = String::new();
                for entry in entries {
                    match entry {
                        TilesetEntry::Brush(brush) => {
                            // Any non-raw brush in the list exports
                            // by name, monster/NPC brushes inserted
                            // by a generic `<brush>` included.
                            if self.brushes.iter().any(|def| def.name == *brush)
                                || self.tilesets.iter().any(|tileset| {
                                    tileset.monster_names.contains(brush)
                                        || tileset.npc_names.contains(brush)
                                })
                            {
                                lines.push_str(&format!(
                                    "\t\t\t<brush name=\"{}\"/>\n",
                                    escape_attribute(brush)
                                ));
                            }
                        }
                        TilesetEntry::Item(id) => {
                            if *id != 0 && item_exists(u32::from(*id)) {
                                lines.push_str(&format!("\t\t\t<item id=\"{id}\"/>\n"));
                            }
                        }
                    }
                }
                // The original writes the category whenever the
                // brush list is non-empty, even if every entry was
                // filtered out above.
                if lines.is_empty() {
                    // pugixml saves a childless element self-closed.
                    body.push_str(&format!("\t\t<{name} />\n"));
                } else {
                    body.push_str(&format!("\t\t<{name}>\n{lines}\t\t</{name}>\n"));
                }
            }
            if !body.is_empty() {
                out.push_str(&format!(
                    "\t<tileset name=\"{}\">\n{body}\t</tileset>\n",
                    escape_attribute(&tileset.name)
                ));
            }
        }
        out.push_str("</materials>\n");
        out
    }

    /// `Brushes::getBrush`: exact name.
    pub fn brush(&self, name: &str) -> Option<&BrushDef> {
        self.brushes.iter().find(|brush| brush.name == name)
    }

    pub fn border(&self, id: u32) -> Option<&BorderDef> {
        self.borders.iter().find(|border| border.id == id)
    }

    pub fn brushes_of_kind<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a BrushDef> {
        self.brushes.iter().filter(move |brush| brush.kind == kind)
    }

    /// `Materials::modify`.
    pub fn modify(&mut self, modified: bool) {
        self.modified = modified;
    }

    /// `Materials::addToTileset`: appends the item's raw brush to the
    /// named tileset's category, creating the tileset when missing
    /// (name match is exact, as the `std::map` key). An unknown item
    /// changes nothing; a metaitem creates the tileset but adds no
    /// entry. Otherwise the type gains `has_raw`/`in_other_tileset`
    /// (so it leaves the synthetic Others list) — except a type
    /// already `in_other_tileset`, whose flags stay as they are.
    /// The caller decides about `modify()`, as in the original.
    pub fn add_to_tileset(
        &mut self,
        items: &mut ItemDatabase,
        tileset_name: &str,
        item_id: u16,
        category: TilesetCategoryType,
    ) -> AddToTilesetOutcome {
        let Some(item) = items.get(item_id) else {
            return AddToTilesetOutcome::UnknownItem;
        };
        let is_metaitem = item.is_metaitem;
        let in_other_tileset = item.in_other_tileset;
        let created_tileset = !self
            .tilesets
            .iter()
            .any(|tileset| tileset.name == tileset_name);
        if created_tileset {
            self.tilesets.push(Tileset {
                name: tileset_name.to_owned(),
                ..Tileset::default()
            });
        }
        if is_metaitem {
            return AddToTilesetOutcome::MetaItem { created_tileset };
        }
        let tileset = self
            .tilesets
            .iter_mut()
            .find(|tileset| tileset.name == tileset_name)
            .expect("tileset just ensured");
        tileset.push_entry(category, TilesetEntry::Item(item_id));
        if !in_other_tileset {
            if let Some(item) = items.get_mut(item_id) {
                item.has_raw = true;
                item.in_other_tileset = true;
            }
        }
        AddToTilesetOutcome::Added { created_tileset }
    }

    /// Tileset names in `TilesetContainer` (name) order. With a
    /// category, only tilesets whose category list is non-empty —
    /// the Move to Tileset dialog's palette-change refill (its
    /// initial list is unfiltered, a constructor quirk).
    pub fn tileset_names(&self, category: Option<TilesetCategoryType>) -> Vec<String> {
        let mut names: Vec<String> = self
            .tilesets
            .iter()
            .filter(|tileset| {
                category.map_or(true, |category| {
                    !tileset.category_entries(category).is_empty()
                })
            })
            .map(|tileset| tileset.name.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// The monster palette's tileset choice (`MonsterPalettePanel::
    /// OnUpdate` after `Materials::createOtherTileset`): "All" first
    /// (the synthetic Others category, every monster type, shown even
    /// when empty), then the non-empty groups in case-insensitive
    /// label order. A group is a datapack folder (underscores become
    /// spaces, first letter upper-cased; a folder that maps to
    /// "Others" contributes only to All) merged into a same-named
    /// tileset when one exists, plus the one tileset the original
    /// does not clear before refilling, "Monsters", whose XML
    /// `<monsters>` entries survive (resolved to canonical type
    /// names, unknown names dropped — the original warned about
    /// those at tileset load and never added them; here resolution
    /// happens against the current database instead of the one at
    /// load time). Every other tileset's XML monster list is
    /// cleared by `createOtherTileset`, so it never shows. Names in
    /// each group are in the palette's display order
    /// (`FillMonsterList`'s case-insensitive stable sort).
    pub fn monster_tileset_groups(&self, monsters: &CreatureDatabase) -> Vec<CreatureTilesetGroup> {
        let mut groups: Vec<CreatureTilesetGroup> = Vec::new();
        // The preserved "Monsters" tileset's XML entries come first
        // in its brushlist; folder monsters append after them.
        if let Some(tileset) = self
            .tilesets
            .iter()
            .find(|tileset| tileset.name == "Monsters")
        {
            let names = resolve_creature_names(&tileset.monster_names, monsters);
            if !names.is_empty() {
                groups.push(CreatureTilesetGroup {
                    label: "Monsters".to_owned(),
                    names,
                });
            }
        }
        for monster in monsters.iter() {
            if monster.folder.is_empty() {
                continue;
            }
            let mut label = monster.folder.replace('_', " ");
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            if label == "Others" {
                continue;
            }
            match groups.iter_mut().find(|group| group.label == label) {
                Some(group) => group.names.push(monster.name.clone()),
                None => groups.push(CreatureTilesetGroup {
                    label,
                    names: vec![monster.name.clone()],
                }),
            }
        }
        groups.retain(|group| !group.names.is_empty());
        for group in &mut groups {
            sort_creature_names(&mut group.names);
        }
        groups.sort_by_key(|group| group.label.to_lowercase());
        let mut all: Vec<String> = monsters
            .iter()
            .map(|monster| monster.name.clone())
            .collect();
        sort_creature_names(&mut all);
        groups.insert(
            0,
            CreatureTilesetGroup {
                label: "All".to_owned(),
                names: all,
            },
        );
        groups
    }

    /// `MonsterDatabase::importXMLFromOT`'s registration of a new
    /// type: its brush is appended to the "Monsters" tileset's
    /// monster category (the one category `createOtherTileset`
    /// does not clear, so the type shows in both "All" and
    /// "Monsters"; a repeat registration duplicates the entry, as
    /// the original's brushlist push does). The original asserts
    /// the tileset exists — `tilesets["Monsters"]` on a materials
    /// set without one is a null deref — here it is created.
    pub fn register_imported_monsters(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let tileset = match self
            .tilesets
            .iter_mut()
            .find(|tileset| tileset.name == "Monsters")
        {
            Some(tileset) => tileset,
            None => {
                self.tilesets.push(Tileset {
                    name: "Monsters".to_owned(),
                    ..Tileset::default()
                });
                self.tilesets.last_mut().expect("just pushed")
            }
        };
        tileset.monster_names.extend(names.iter().cloned());
    }

    /// The NPC palette's tileset choice (`NpcPalettePanel::OnUpdate`
    /// after `Materials::createNpcTileset`): tilesets in
    /// `TilesetContainer` (byte name) order whose NPC category is
    /// non-empty, plus "NPCs" even when empty. The synthetic NPCs
    /// group holds the types no XML `<npcs>` section claimed: the
    /// original only adds a type there when it has no brush yet or
    /// is already flagged `in_other_tileset`, so a type listed in
    /// any tileset stays out of NPCs. XML entries resolve to
    /// canonical type names, unknown names dropped (warned about
    /// at load in the original). Names are in the palette's
    /// display order (`SortableListBox::Sort`, case-insensitive).
    pub fn npc_tileset_groups(&self, npcs: &CreatureDatabase) -> Vec<CreatureTilesetGroup> {
        let mut claimed: HashSet<String> = HashSet::new();
        let mut groups: Vec<CreatureTilesetGroup> = Vec::new();
        for tileset in &self.tilesets {
            let names = resolve_creature_names(&tileset.npc_names, npcs);
            for name in &names {
                claimed.insert(name.to_ascii_lowercase());
            }
            // `createNpcTileset` clears the NPCs tileset and only
            // re-adds types flagged `in_other_tileset` or brushless,
            // so an NPC listed in the XML NPCs section vanishes
            // from the palette instead of showing there.
            if tileset.name == "NPCs" {
                continue;
            }
            if !names.is_empty() {
                groups.push(CreatureTilesetGroup {
                    label: tileset.name.clone(),
                    names,
                });
            }
        }
        let synthetic: Vec<String> = npcs
            .iter()
            .filter(|npc| {
                !claimed.contains(&npc.name.to_ascii_lowercase())
                    || (npc.in_other_tileset
                        && !self.tilesets.iter().any(|tileset| {
                            tileset.name == "NPCs"
                                && tileset
                                    .npc_names
                                    .iter()
                                    .any(|name| name.eq_ignore_ascii_case(&npc.name))
                        }))
            })
            .map(|npc| npc.name.clone())
            .collect();
        groups.push(CreatureTilesetGroup {
            label: "NPCs".to_owned(),
            names: synthetic,
        });
        for group in &mut groups {
            sort_creature_names(&mut group.names);
        }
        groups.sort_by(|a, b| a.label.cmp(&b.label));
        groups
    }
}

/// One entry of the monster/NPC palette tileset choice: the label
/// shown and the creature type names it lists, in display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatureTilesetGroup {
    pub label: String,
    pub names: Vec<String>,
}

fn resolve_creature_names(names: &[String], database: &CreatureDatabase) -> Vec<String> {
    names
        .iter()
        .filter_map(|name| database.get(name).map(|creature| creature.name.clone()))
        .collect()
}

/// `wxString::CmpNoCase` ordering as the palettes sort their lists:
/// case-insensitive, stable for equal names.
fn sort_creature_names(names: &mut [String]) {
    names.sort_by_key(|name| name.to_lowercase());
}

/// `MonsterPalettePanel::FillMonsterList` name search: the search
/// text (already lower-cased by the caller, as `OnChangeMonster
/// NameSearch` does) is a `std::regex` matched against the
/// lower-cased monster name; a pattern that does not compile falls
/// back to a plain substring match. The matcher covers the
/// ECMAScript subset a name search plausibly uses (literals, `.`,
/// classes, anchors, alternation, groups, `* + ? {n,m}` and the
/// `\d \w \s` families); backreferences and lookaround do not
/// compile here and take the substring fallback instead.
pub fn monster_name_matches(name: &str, search_lower: &str) -> bool {
    if search_lower.is_empty() {
        return true;
    }
    let name_lower = name.to_ascii_lowercase();
    match NameRegex::compile(search_lower) {
        Some(regex) => regex.is_match(&name_lower),
        None => name_lower.contains(search_lower),
    }
}

/// A small backtracking regex engine for the monster name search;
/// see [`monster_name_matches`] for the supported subset.
struct NameRegex {
    alternatives: Vec<Vec<NameRegexAtom>>,
}

#[derive(Clone)]
struct NameRegexAtom {
    kind: NameRegexKind,
    min: usize,
    max: Option<usize>,
}

#[derive(Clone)]
enum NameRegexKind {
    Char(char),
    AnyChar,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
        classes: Vec<NameRegexClass>,
    },
    Start,
    End,
    Group(Vec<Vec<NameRegexAtom>>),
}

#[derive(Clone, Copy)]
enum NameRegexClass {
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
}

impl NameRegexClass {
    fn matches(self, ch: char) -> bool {
        match self {
            Self::Digit => ch.is_ascii_digit(),
            Self::NotDigit => !ch.is_ascii_digit(),
            Self::Word => ch.is_ascii_alphanumeric() || ch == '_',
            Self::NotWord => !(ch.is_ascii_alphanumeric() || ch == '_'),
            Self::Space => ch.is_whitespace(),
            Self::NotSpace => !ch.is_whitespace(),
        }
    }
}

impl NameRegex {
    fn compile(pattern: &str) -> Option<Self> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut parser = NameRegexParser {
            chars: &chars,
            pos: 0,
        };
        let alternatives = parser.alternatives()?;
        if parser.pos != chars.len() {
            return None;
        }
        Some(Self { alternatives })
    }

    fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        let mut budget = 200_000usize;
        (0..=chars.len()).any(|start| {
            self.alternatives.iter().any(|alternative| {
                match_atoms(alternative, &chars, start, &mut budget)
                    .is_some_and(|ends| !ends.is_empty())
            })
        })
    }
}

struct NameRegexParser<'a> {
    chars: &'a [char],
    pos: usize,
}

impl NameRegexParser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn alternatives(&mut self) -> Option<Vec<Vec<NameRegexAtom>>> {
        let mut alternatives = vec![self.sequence()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            alternatives.push(self.sequence()?);
        }
        Some(alternatives)
    }

    fn sequence(&mut self) -> Option<Vec<NameRegexAtom>> {
        let mut atoms = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == '|' || ch == ')' {
                break;
            }
            let mut atom = self.atom()?;
            // Quantifiers; a lazy `?` suffix does not change whether
            // a search matches, so it is accepted and ignored.
            match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    atom.min = 0;
                    atom.max = None;
                }
                Some('+') => {
                    self.pos += 1;
                    atom.min = 1;
                    atom.max = None;
                }
                Some('?') => {
                    self.pos += 1;
                    atom.min = 0;
                    atom.max = Some(1);
                }
                Some('{') => {
                    if let Some((min, max)) = self.brace_quantifier() {
                        atom.min = min;
                        atom.max = max;
                    }
                }
                _ => {}
            }
            if self.peek() == Some('?') && (atom.min != 1 || atom.max != Some(1)) {
                self.pos += 1;
            }
            atoms.push(atom);
        }
        Some(atoms)
    }

    /// `{n}`, `{n,}`, `{n,m}`; anything else leaves the `{` to be
    /// read as a literal, as ECMAScript does.
    fn brace_quantifier(&mut self) -> Option<(usize, Option<usize>)> {
        let mut pos = self.pos + 1;
        let read_number = |pos: &mut usize| -> Option<usize> {
            let start = *pos;
            let mut value = 0usize;
            while let Some(ch) = self.chars.get(*pos) {
                let Some(digit) = ch.to_digit(10) else { break };
                value = value.saturating_mul(10).saturating_add(digit as usize);
                *pos += 1;
            }
            (*pos > start).then_some(value)
        };
        let min = read_number(&mut pos)?;
        let max = match self.chars.get(pos) {
            Some('}') => {
                pos += 1;
                Some(min)
            }
            Some(',') => {
                pos += 1;
                if self.chars.get(pos) == Some(&'}') {
                    pos += 1;
                    None
                } else {
                    let max = read_number(&mut pos)?;
                    if self.chars.get(pos) != Some(&'}') || max < min {
                        return None;
                    }
                    pos += 1;
                    Some(max)
                }
            }
            _ => return None,
        };
        self.pos = pos;
        Some((min, max))
    }

    fn atom(&mut self) -> Option<NameRegexAtom> {
        let kind = match self.bump()? {
            '.' => NameRegexKind::AnyChar,
            '^' => NameRegexKind::Start,
            '$' => NameRegexKind::End,
            '(' => {
                // `(?:...)` only; lookaround and named groups do not
                // compile here.
                if self.peek() == Some('?') {
                    self.pos += 1;
                    if self.bump() != Some(':') {
                        return None;
                    }
                }
                let alternatives = self.alternatives()?;
                if self.bump() != Some(')') {
                    return None;
                }
                NameRegexKind::Group(alternatives)
            }
            '[' => self.class()?,
            '\\' => self.escape()?,
            '*' | '+' | '?' => return None,
            ch => NameRegexKind::Char(ch),
        };
        Some(NameRegexAtom {
            kind,
            min: 1,
            max: Some(1),
        })
    }

    fn escape(&mut self) -> Option<NameRegexKind> {
        let class = |class| NameRegexKind::Class {
            negated: false,
            ranges: Vec::new(),
            classes: vec![class],
        };
        Some(match self.bump()? {
            'd' => class(NameRegexClass::Digit),
            'D' => class(NameRegexClass::NotDigit),
            'w' => class(NameRegexClass::Word),
            'W' => class(NameRegexClass::NotWord),
            's' => class(NameRegexClass::Space),
            'S' => class(NameRegexClass::NotSpace),
            'n' => NameRegexKind::Char('\n'),
            'r' => NameRegexKind::Char('\r'),
            't' => NameRegexKind::Char('\t'),
            'f' => NameRegexKind::Char('\u{c}'),
            'v' => NameRegexKind::Char('\u{b}'),
            '0' => NameRegexKind::Char('\0'),
            ch if ch.is_ascii_punctuation() || ch == ' ' => NameRegexKind::Char(ch),
            _ => return None,
        })
    }

    fn class(&mut self) -> Option<NameRegexKind> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        let mut classes = Vec::new();
        let mut first = true;
        loop {
            let ch = self.bump()?;
            if ch == ']' && !first {
                break;
            }
            first = false;
            let lo = if ch == '\\' {
                match self.escape()? {
                    NameRegexKind::Char(ch) => ch,
                    NameRegexKind::Class { classes: inner, .. } => {
                        classes.extend(inner);
                        continue;
                    }
                    _ => return None,
                }
            } else {
                ch
            };
            if self.peek() == Some('-')
                && self
                    .chars
                    .get(self.pos + 1)
                    .is_some_and(|next| *next != ']')
            {
                self.pos += 1;
                let hi = match self.bump()? {
                    '\\' => match self.escape()? {
                        NameRegexKind::Char(ch) => ch,
                        _ => return None,
                    },
                    ch => ch,
                };
                if hi < lo {
                    return None;
                }
                ranges.push((lo, hi));
            } else {
                ranges.push((lo, lo));
            }
        }
        Some(NameRegexKind::Class {
            negated,
            ranges,
            classes,
        })
    }
}

/// All end positions `atoms` can reach from `pos` (deduplicated),
/// or `None` when the step budget runs out.
fn match_atoms(
    atoms: &[NameRegexAtom],
    text: &[char],
    pos: usize,
    budget: &mut usize,
) -> Option<Vec<usize>> {
    let Some((atom, rest)) = atoms.split_first() else {
        return Some(vec![pos]);
    };
    // Positions reachable after k repetitions, k = 0..=max.
    let mut levels: Vec<Vec<usize>> = vec![vec![pos]];
    loop {
        let count = levels.len() - 1;
        if atom.max.is_some_and(|max| count >= max) {
            break;
        }
        let mut next: Vec<usize> = Vec::new();
        for &at in levels.last().expect("levels is never empty") {
            for end in match_atom_once(atom, text, at, budget)? {
                if !next.contains(&end) {
                    next.push(end);
                }
            }
        }
        // Zero-width atoms (anchors, empty groups) reach no new
        // position; one such level satisfies the minimum, further
        // repetitions would loop forever.
        let seen: Vec<usize> = levels.iter().flatten().copied().collect();
        if next.is_empty() || next.iter().all(|end| seen.contains(end)) {
            if !next.is_empty() && levels.len() == 1 {
                levels.push(next);
            }
            break;
        }
        levels.push(next);
    }
    let mut ends: Vec<usize> = Vec::new();
    for (count, positions) in levels.iter().enumerate() {
        if count < atom.min {
            continue;
        }
        for &at in positions {
            for end in match_atoms(rest, text, at, budget)? {
                if !ends.contains(&end) {
                    ends.push(end);
                }
            }
        }
    }
    Some(ends)
}

fn match_atom_once(
    atom: &NameRegexAtom,
    text: &[char],
    pos: usize,
    budget: &mut usize,
) -> Option<Vec<usize>> {
    *budget = budget.checked_sub(1)?;
    let single = |matches: bool| matches.then_some(vec![pos + 1]).unwrap_or_default();
    Some(match &atom.kind {
        NameRegexKind::Char(ch) => single(text.get(pos) == Some(ch)),
        NameRegexKind::AnyChar => single(text.get(pos).is_some_and(|ch| *ch != '\n')),
        NameRegexKind::Class {
            negated,
            ranges,
            classes,
        } => single(text.get(pos).is_some_and(|ch| {
            let inside = ranges.iter().any(|(lo, hi)| lo <= ch && ch <= hi)
                || classes.iter().any(|class| class.matches(*ch));
            inside != *negated
        })),
        NameRegexKind::Start => {
            if pos == 0 {
                vec![pos]
            } else {
                Vec::new()
            }
        }
        NameRegexKind::End => {
            if pos == text.len() {
                vec![pos]
            } else {
                Vec::new()
            }
        }
        NameRegexKind::Group(alternatives) => {
            let mut ends = Vec::new();
            for alternative in alternatives {
                for end in match_atoms(alternative, text, pos, budget)? {
                    if !ends.contains(&end) {
                        ends.push(end);
                    }
                }
            }
            ends
        }
    })
}

/// Applies one `<brush>` element to a (possibly pre-existing) definition,
/// in child order, like `GroundBrush::load` for the ground-relevant
/// children. Other kinds keep their specifics in `raw`.
fn apply_brush(
    brush: &mut BrushDef,
    element: &XmlElement,
    known: &[(String, String)],
    border_ids: &[u32],
    warnings: &mut Vec<String>,
) {
    if brush.kind.is_empty() {
        if let Some(kind) = element.attr("type") {
            brush.kind = kind.to_owned();
        }
    }
    // Per-kind `load` look ids (present attribute overwrites, even
    // unparsable reading 0): ground reads only `lookid`; wall,
    // carpet and doodad read `lookid` then `server_lookid` (a
    // redefinition with only `lookid` drops the server id, one
    // with only `server_lookid` keeps the stored look id under
    // it); table resolves `server_lookid` first and reads
    // `lookid` only while its look id is still 0.
    if brush.is_ground() {
        if let Some(value) = element.attr("lookid") {
            brush.look_id = Some(u32::from(parse_pugi_u16(value)));
        }
        if let Some(value) = element.attr("z-order") {
            brush.z_order = Some(parse_pugi_i32(value));
        }
        if element.attr("solo_optional").is_some() {
            brush.solo_optional = element.attr_bool("solo_optional");
        }
        if element.attr("randomize").is_some() {
            brush.randomize = element.attr_bool("randomize");
        }
    } else if brush.is_table() {
        if let Some(value) = element.attr("server_lookid") {
            brush.server_look_id = Some(u32::from(parse_pugi_u16(value)));
            // A resolved-0 server id falls back to this node's
            // `lookid` (absent reads 0), not an earlier look id.
            brush.look_id = Some(
                element
                    .attr("lookid")
                    .map_or(0, |value| u32::from(parse_pugi_u16(value))),
            );
        } else if brush.server_look_id.is_none()
            && brush.look_id.unwrap_or(0) == 0
            && element.attr("lookid").is_some()
        {
            brush.look_id = Some(u32::from(parse_pugi_u16(
                element.attr("lookid").expect("checked"),
            )));
        }
    } else if !brush.is_doodad() {
        if let Some(value) = element.attr("lookid") {
            brush.look_id = Some(u32::from(parse_pugi_u16(value)));
            brush.server_look_id = None;
        }
        if let Some(value) = element.attr("server_lookid") {
            brush.server_look_id = Some(u32::from(parse_pugi_u16(value)));
        }
    }
    if brush.is_doodad() {
        parse_doodad(brush, element, warnings);
    }
    brush.raw = element.clone();

    for child in &element.children {
        match child.name.to_ascii_lowercase().as_str() {
            // Doodad items/composites/alternates are parsed by
            // `parse_doodad`; they are not ground items. Top-level
            // item/border/optional/clear_borders are ground-only:
            // the wall/carpet/table loaders ignore them.
            "item" if brush.is_doodad() => {}
            "item" if brush.is_ground() => {
                // `GroundBrush::load`: the id truncates to
                // `uint16_t`; id 0 (missing/unparsable/65536)
                // warns and aborts the rest of this load (the
                // randomize zeroing below included). Unknown,
                // non-ground and already-claimed ids abort the
                // same way in the original, but need the item
                // database this loader does not have.
                let id = child.attr("id").map_or(0, parse_pugi_u16);
                if id == 0 {
                    warnings.push("\nInvalid item id 0".to_owned());
                    return;
                }
                brush.items.push(BrushItem {
                    id: u32::from(id),
                    chance: child.attr("chance").map_or(0, parse_pugi_i32),
                });
            }
            "border" if brush.is_ground() => {
                if let Some(border) = parse_brush_border(child, known, border_ids, warnings) {
                    brush.sticky_border_flags.0 |= border.outer && border.to != BorderTarget::None;
                    brush.sticky_border_flags.1 |= !border.outer && border.to != BorderTarget::None;
                    brush.sticky_border_flags.2 |= border.outer && border.to == BorderTarget::None;
                    brush.sticky_border_flags.3 |= !border.outer && border.to == BorderTarget::None;
                    brush.borders.push(border);
                }
            }
            "optional" if brush.is_ground() => {
                if brush.optional_border.is_some() {
                    warnings.push("\nDuplicate optional borders!".to_owned());
                } else if let Some(optional) = parse_autoborder_ref(child, border_ids, warnings) {
                    brush.sticky_border_flags.0 = true;
                    brush.sticky_border_flags.2 = true;
                    brush.optional_border = Some(optional);
                }
            }
            // Only the terrain brushes read friend/enemy children:
            // ground takes both, wall only `friend` (and its `all`
            // is commented out in the original, so a wall is never
            // friend-of-all); carpet/table/doodad ignore both. The
            // name resolves through `getBrush` at load time: an
            // as-yet-undefined (or differently-cased) name warns
            // and is not added, though ground still flips
            // `hate_friends` for the node.
            "friend" | "enemy" if brush.is_ground() || brush.is_wall() => {
                let enemy = child.name.eq_ignore_ascii_case("enemy");
                if brush.is_wall() && enemy {
                    // `WallBrush::load` has no enemy branch.
                } else {
                    if let Some(name) = child.attr("name").filter(|name| !name.is_empty()) {
                        if name == "all" {
                            if brush.is_ground() {
                                brush.friends.push(name.to_owned());
                            }
                        } else if let Some((_, kind)) =
                            known.iter().find(|(known_name, _)| known_name == name)
                        {
                            brush.friends.push(name.to_owned());
                            if brush.is_wall() && child.attr_bool("redirect") {
                                if kind != "wall" && kind != "wall decoration" {
                                    warnings.push(format!(
                                        "Wall brush redirect link: '{name}' is not a wall brush."
                                    ));
                                } else if brush.redirect.is_some() {
                                    warnings.push(format!(
                                        "Wall brush '{}' has more than one redirect link.",
                                        brush.name
                                    ));
                                } else {
                                    brush.redirect = Some(name.to_owned());
                                }
                            }
                        } else {
                            warnings.push(format!("Brush '{name}' is not defined."));
                        }
                    }
                    if brush.is_ground() {
                        brush.hate_friends = enemy;
                    }
                }
            }
            "wall" if brush.is_wall() => parse_wall_block(brush, child, warnings),
            "carpet" if brush.is_carpet() => parse_carpet_block(brush, child, warnings),
            "table" if brush.is_table() => parse_table_block(brush, child, warnings),
            "railing" if brush.is_wall() => {
                // Resolved through `getBrush` at load: only an
                // already-defined wall brush counts.
                let name = child.attr("name").unwrap_or_default();
                if known.iter().any(|(known_name, kind)| {
                    known_name == name && (kind == "wall" || kind == "wall decoration")
                }) {
                    brush.railing = Some(name.to_owned());
                    brush.railing_targets.push(name.to_owned());
                } else {
                    warnings.push(format!("Wall brush railing: '{name}' is not a wall brush."));
                }
            }
            "clear_borders" if brush.is_ground() => brush.borders.clear(),
            "clear_friends" if brush.is_ground() => {
                brush.friends.clear();
                brush.hate_friends = false;
            }
            _ => {}
        }
    }
    // `GroundBrush::load` ends by forcing randomize off at zero
    // total chance; a later redefinition adding items does not
    // restore it, and other kinds never touch it.
    if brush.is_ground() && brush.total_chance() == 0 {
        brush.randomize = false;
    }
}

/// One `<wall type="…">` block of a wall brush (`WallBrush::load`).
/// Item/door entries append across redefinitions. Ids are pugixml
/// `as_uint` truncated to `uint16_t` (70000 reads as 4464, 65536 as
/// the invalid 0, -1 as 65535) and chances `as_int`. A bad entry
/// breaks out of the block only, as in the original; the entries
/// already read stay. An unknown door type still classifies the
/// item (the original stamps `isWall`/`isBrushDoor`/alignment/open/
/// hate before it validates the type name), recorded here as a
/// `DoorKind::Undefined` door entry. Warning wording is the
/// original's, trailing newlines included.
fn parse_wall_block(brush: &mut BrushDef, element: &XmlElement, warnings: &mut Vec<String>) {
    let Some(type_name) = element.attr("type").filter(|name| !name.is_empty()) else {
        warnings.push("Could not read type tag of wall node\n".to_owned());
        return;
    };
    let Some(alignment) = WallAlignment::from_wall_type(type_name) else {
        warnings.push(format!("Unknown wall alignment '{type_name}'\n"));
        return;
    };
    for child in &element.children {
        match child.name.to_ascii_lowercase().as_str() {
            "item" => {
                let id = child.attr("id").map_or(0, parse_pugi_u16);
                if id == 0 {
                    warnings.push("Could not read id tag of item node\n".to_owned());
                    break;
                }
                brush.wall_items.push((
                    alignment,
                    BrushItem {
                        id: u32::from(id),
                        chance: child.attr("chance").map_or(0, parse_pugi_i32),
                    },
                ));
                brush.wall_stamps.push(WallStamp {
                    id: u32::from(id),
                    alignment,
                    door: None,
                    hate: false,
                });
            }
            "door" => {
                let id = child.attr("id").map_or(0, parse_pugi_u16);
                if id == 0 {
                    warnings.push("Could not read id tag of door node\n".to_owned());
                    break;
                }
                let Some(kind_name) = child.attr("type").filter(|name| !name.is_empty()) else {
                    warnings.push("Could not read type tag of door node\n".to_owned());
                    continue;
                };
                let open = match child.attr("open") {
                    Some(_) => child.attr_bool("open"),
                    None => {
                        if !matches!(kind_name, "window" | "any window" | "hatch window") {
                            warnings.push("Could not read open tag of door node\n".to_owned());
                            break;
                        }
                        true
                    }
                };
                let kinds: &[DoorKind] = match kind_name {
                    "normal" => &[DoorKind::Normal],
                    "locked" => &[DoorKind::Locked],
                    "quest" => &[DoorKind::Quest],
                    "magic" => &[DoorKind::Magic],
                    "archway" => &[DoorKind::Archway],
                    "window" => &[DoorKind::Window],
                    "hatch_window" | "hatch window" => &[DoorKind::HatchWindow],
                    "any window" => &[DoorKind::Window, DoorKind::HatchWindow],
                    "any door" => &[
                        DoorKind::Archway,
                        DoorKind::Normal,
                        DoorKind::Locked,
                        DoorKind::Quest,
                        DoorKind::Magic,
                    ],
                    "any" => &[
                        DoorKind::Window,
                        DoorKind::HatchWindow,
                        DoorKind::Archway,
                        DoorKind::Normal,
                        DoorKind::Locked,
                        DoorKind::Quest,
                        DoorKind::Magic,
                    ],
                    _ => {
                        warnings.push(format!("Unknown door type '{kind_name}'\n"));
                        brush.wall_doors.push(WallDoor {
                            alignment,
                            kind: DoorKind::Undefined,
                            id: u32::from(id),
                            open,
                            hate: child.attr_bool("hate"),
                        });
                        brush.wall_stamps.push(WallStamp {
                            id: u32::from(id),
                            alignment,
                            door: Some((DoorKind::Undefined, open)),
                            hate: child.attr_bool("hate"),
                        });
                        break;
                    }
                };
                for &kind in kinds {
                    brush.wall_doors.push(WallDoor {
                        alignment,
                        kind,
                        id: u32::from(id),
                        open,
                        hate: child.attr_bool("hate"),
                    });
                }
                brush.wall_stamps.push(WallStamp {
                    id: u32::from(id),
                    alignment,
                    door: Some((kinds[0], open)),
                    hate: child.attr_bool("hate"),
                });
            }
            _ => {}
        }
    }
}

/// One `<carpet align="…">` block of a carpet brush
/// (`CarpetBrush::load`). With `<item>` children each needs `id` and
/// `chance` (both pugixml `as_int`; the id truncates to `uint16_t`
/// through `getRawItemType`/`CarpetType::id`, so 70000 reads as 4464
/// and -1 as 65535); without them the block's own `id` (`as_uint`
/// truncated to `uint16_t`) is the single piece at chance 1, marked
/// local (see [`BrushDef::carpet_items`]). Warning wording is the
/// original's, trailing newlines included.
fn parse_carpet_block(brush: &mut BrushDef, element: &XmlElement, warnings: &mut Vec<String>) {
    let Some(align) = element.attr("align") else {
        warnings.push("Could not read alignment tag of carpet node\n".to_owned());
        return;
    };
    let Some(alignment) = CarpetAlignment::from_align(align) else {
        warnings.push("Invalid alignment of carpet node\n".to_owned());
        return;
    };
    let items: Vec<_> = element.children_named("item").collect();
    if items.is_empty() {
        match element.attr("id") {
            Some(id) => brush.carpet_items.push((
                alignment,
                BrushItem {
                    id: u32::from(parse_pugi_u16(id)),
                    chance: 1,
                },
                true,
            )),
            None => warnings.push("Could not read id tag of carpet node\n".to_owned()),
        }
        return;
    }
    for item in items {
        let Some(id) = item.attr("id") else {
            warnings.push("Could not read id tag of item node\n".to_owned());
            continue;
        };
        let id = parse_pugi_i32(id) as u16;
        if id == 0 {
            // `getRawItemType(0)` is null: skipped with the
            // unknown-type warning, chance unread.
            warnings.push("There is no itemtype with id 0".to_owned());
            continue;
        }
        let Some(chance) = item.attr("chance") else {
            warnings.push("Could not read chance tag of item node\n".to_owned());
            continue;
        };
        brush.carpet_items.push((
            alignment,
            BrushItem {
                id: u32::from(id),
                chance: parse_pugi_i32(chance),
            },
            false,
        ));
    }
}

/// One `<table align="…">` block of a table brush (`TableBrush::load`).
/// An item whose id reads as 0 aborts the rest of the block (later
/// blocks still load), as in the original; the id is pugixml
/// `as_uint` truncated to `uint16_t`, so 65536 reads as 0 and 70000
/// as 4464. Chance is `as_int`, defaulting to 0.
fn parse_table_block(brush: &mut BrushDef, element: &XmlElement, warnings: &mut Vec<String>) {
    let Some(align) = element.attr("align").filter(|align| !align.is_empty()) else {
        warnings.push("Could not read type tag of table node\n".to_owned());
        return;
    };
    let Some(alignment) = TableAlignment::from_align(align) else {
        warnings.push(format!("Unknown table alignment '{align}'\n"));
        return;
    };
    for item in element.children_named("item") {
        let id = item.attr("id").map_or(0, parse_pugi_u16);
        if id == 0 {
            warnings.push("Could not read id tag of item node\n".to_owned());
            break;
        }
        brush.table_items.push((
            alignment,
            BrushItem {
                id: u32::from(id),
                chance: item.attr("chance").map_or(0, parse_pugi_i32),
            },
        ));
    }
}

/// `DoodadBrush::load`: attributes, then every `<alternate>` block,
/// then the brush element itself as an alternative source — its
/// top-level `<item>`/`<composite>` children append to the last
/// alternative (creating one when there is none), even when they
/// appear before the `<alternate>` blocks in the XML.
fn parse_doodad(brush: &mut BrushDef, element: &XmlElement, warnings: &mut Vec<String>) {
    // `look_id` is a `uint16_t` read with `as_uint`, and
    // `server_lookid` goes through `getItemType(uint16_t)`: a
    // present attribute overwrites even when unparsable (reads 0),
    // and prefix digits count (`"123abc"` reads 123).
    if let Some(value) = element.attr("lookid") {
        brush.look_id = Some(u32::from(parse_pugi_u16(value)));
    }
    if let Some(value) = element.attr("server_lookid") {
        brush.server_look_id = Some(u32::from(parse_pugi_u16(value)));
    }
    if element.attr("on_blocking").is_some() {
        brush.on_blocking = element.attr_bool("on_blocking");
    }
    if element.attr("on_duplicate").is_some() {
        brush.on_duplicate = element.attr_bool("on_duplicate");
    }
    // `redo_borders` wins over the `reborder` alias when both appear.
    if element.attr("redo_borders").is_some() {
        brush.redo_borders = element.attr_bool("redo_borders");
    } else if element.attr("reborder").is_some() {
        brush.redo_borders = element.attr_bool("reborder");
    }
    if element.attr("one_size").is_some() {
        brush.one_size = element.attr_bool("one_size");
    }
    if element.attr("draggable").is_some() {
        brush.draggable = element.attr_bool("draggable");
    }
    if element.attr_bool("remove_optional_border") {
        if !brush.redo_borders {
            warnings.push("remove_optional_border will not work without redo_borders\n".to_owned());
        }
        brush.remove_optional_border = true;
    }
    if let Some(thickness) = element.attr("thickness") {
        if let Some((low, ceiling)) = thickness.split_once('/') {
            brush.thickness = parse_leading_i32(low);
            brush.thickness_ceiling = parse_leading_i32(ceiling);
        }
    }
    for child in element.children_named("alternate") {
        let mut alternative = DoodadAlternative::default();
        parse_doodad_alternative(&mut alternative, child, warnings);
        brush.doodad_alternatives.push(alternative);
    }
    if brush.doodad_alternatives.is_empty() {
        brush.doodad_alternatives.push(DoodadAlternative::default());
    }
    let last = brush.doodad_alternatives.last_mut().expect("just ensured");
    parse_doodad_alternative(last, element, warnings);
}

/// pugixml `as_uint` into a `uint16_t`: `strtoul` prefix semantics
/// (leading whitespace/sign/digits, negative wraps, overflow clamps),
/// then truncation to 16 bits.
fn parse_pugi_u16(value: &str) -> u16 {
    let value = value.trim_start();
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut result: u64 = 0;
    let mut any = false;
    for ch in digits.chars() {
        let Some(digit) = ch.to_digit(10) else { break };
        any = true;
        result = result.saturating_mul(10).saturating_add(u64::from(digit));
    }
    if !any {
        return 0;
    }
    if negative {
        result = result.wrapping_neg();
    }
    result as u16
}

/// pugixml `as_int`: `strtol` prefix semantics (leading
/// whitespace/sign/digits, 0 on no digits), clamped to the `int`
/// range on overflow.
fn parse_pugi_i32(value: &str) -> i32 {
    let value = value.trim_start();
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut result: i64 = 0;
    let mut any = false;
    for ch in digits.chars() {
        let Some(digit) = ch.to_digit(10) else { break };
        any = true;
        result = result.saturating_mul(10).saturating_add(i64::from(digit));
        if result > i64::from(i32::MAX) + 1 {
            result = i64::from(i32::MAX) + 1;
        }
    }
    if !any {
        return 0;
    }
    if negative {
        (-result).max(i64::from(i32::MIN)) as i32
    } else {
        result.min(i64::from(i32::MAX)) as i32
    }
}

/// `std::stoi` prefix semantics: leading whitespace/sign/digits, 0 on
/// no digits or overflow.
fn parse_leading_i32(value: &str) -> i32 {
    let value = value.trim_start();
    let digits: String = value
        .chars()
        .enumerate()
        .take_while(|(index, ch)| ch.is_ascii_digit() || (*index == 0 && matches!(ch, '+' | '-')))
        .map(|(_, ch)| ch)
        .collect();
    digits.parse().unwrap_or(0)
}

fn parse_doodad_item(element: &XmlElement) -> Option<DoodadItem> {
    // `Item::Create(xml)`: id and count are `uint16_t` read with
    // `as_uint` (prefix digits, truncation, unparsable reads 0);
    // id 0 (or missing) creates nothing. A present `count` wins
    // over `subtype` even when it reads 0.
    let id = element.attr("id").map_or(0, parse_pugi_u16);
    if id == 0 {
        return None;
    }
    let count = match element.attr("count").or_else(|| element.attr("subtype")) {
        Some(value) => u32::from(parse_pugi_u16(value)),
        None => 1,
    };
    Some(DoodadItem {
        id: u32::from(id),
        count,
        chance: 0,
    })
}

/// `DoodadBrush::loadAlternative`: `<item chance>` singles and
/// `<composite chance><tile x y z><item/></tile></composite>` blocks;
/// other children (including nested `<alternate>`) are ignored.
fn parse_doodad_alternative(
    alternative: &mut DoodadAlternative,
    element: &XmlElement,
    warnings: &mut Vec<String>,
) {
    for child in &element.children {
        match child.name.to_ascii_lowercase().as_str() {
            "item" => {
                let Some(chance) = child.attr("chance") else {
                    warnings.push("Can't read chance tag of doodad item node.".into());
                    continue;
                };
                let Some(mut item) = parse_doodad_item(child) else {
                    warnings.push("Can't create item from doodad item node.".into());
                    continue;
                };
                item.chance = parse_pugi_i32(chance);
                alternative.single_items.push(item);
            }
            "composite" => {
                let Some(chance) = child.attr("chance") else {
                    warnings.push("Can't read chance tag of doodad item node.".into());
                    continue;
                };
                let mut composite = DoodadComposite {
                    chance: parse_pugi_i32(chance),
                    tiles: Vec::new(),
                };
                for tile in child.children_named("tile") {
                    let Some(x) = tile.attr("x").map(parse_pugi_i32) else {
                        warnings
                            .push("Couldn't read positionX values of composite tile node.".into());
                        continue;
                    };
                    let Some(y) = tile.attr("y").map(parse_pugi_i32) else {
                        warnings
                            .push("Couldn't read positionY values of composite tile node.".into());
                        continue;
                    };
                    let z = tile.attr("z").map(parse_pugi_i32).unwrap_or(0);
                    if !(-0x7fff..=0x7fff).contains(&x) {
                        warnings.push("Invalid range of x value on composite tile node.".into());
                        continue;
                    }
                    if !(-0x7fff..=0x7fff).contains(&y) {
                        warnings.push("Invalid range of y value on composite tile node.".into());
                        continue;
                    }
                    if !(-0x7..=0x7).contains(&z) {
                        warnings.push("Invalid range of z value on composite tile node.".into());
                        continue;
                    }
                    let items: Vec<DoodadItem> = tile
                        .children_named("item")
                        .filter_map(parse_doodad_item)
                        .collect();
                    if !items.is_empty() {
                        composite.tiles.push(DoodadCompositeTile {
                            offset: (x, y, z),
                            items,
                        });
                    }
                }
                alternative.composite_items.push(composite);
            }
            _ => {}
        }
    }
}

fn parse_brush_border(
    element: &XmlElement,
    known: &[(String, String)],
    border_ids: &[u32],
    warnings: &mut Vec<String>,
) -> Option<BrushBorder> {
    // `GroundBrush::load` border branch: an `id` (read as `int`)
    // wins over inline `ground_equivalent`; neither is a silent
    // skip. Id 0 keeps the block with no autoborder; an id not
    // yet defined at this point of the load warns and drops the
    // block, as does a `to` brush `getBrush` cannot find yet.
    let autoborder = match (element.attr("id"), element.attr("ground_equivalent")) {
        (Some(id), _) => {
            let id = parse_pugi_i32(id);
            if id == 0 {
                None
            } else if id > 0 && border_ids.contains(&(id as u32)) {
                Some(AutoBorderRef::Id(id as u32))
            } else {
                warnings.push(format!("\nCould not find border id {id}"));
                return None;
            }
        }
        (None, Some(equivalent)) => {
            if parse_pugi_u16(equivalent) == 0 {
                warnings.push("Invalid id of ground dependency equivalent item.\n".into());
                warnings.push("Ground id 0 dependency equivalent is not a ground item.\n".into());
            }
            Some(AutoBorderRef::Inline(parse_border(element, true, warnings)))
        }
        (None, None) => return None,
    };
    let to = match element.attr("to") {
        None | Some("all") => BorderTarget::All,
        Some("none") => BorderTarget::None,
        Some(name) => {
            if known.iter().any(|(known_name, _)| known_name == name) {
                BorderTarget::Brush(name.to_owned())
            } else {
                warnings.push(format!("To brush {name} doesn't exist."));
                return None;
            }
        }
    };
    Some(BrushBorder {
        outer: element.attr("align") != Some("inner"),
        to,
        super_: element.attr_bool("super"),
        autoborder,
        specific_cases: element
            .children_named("specific")
            .map(parse_specific_case)
            .collect(),
    })
}

fn parse_autoborder_ref(
    element: &XmlElement,
    border_ids: &[u32],
    warnings: &mut Vec<String>,
) -> Option<AutoBorderRef> {
    // Optional branch: inline `ground_equivalent` wins over `id`
    // (the reverse of the normal border branch); a zero equivalent
    // or an as-yet-undefined id warns and skips.
    if let Some(equivalent) = element.attr("ground_equivalent") {
        if parse_pugi_u16(equivalent) == 0 {
            warnings.push("Invalid id of ground dependency equivalent item.\n".into());
            return None;
        }
        Some(AutoBorderRef::Inline(parse_border(element, true, warnings)))
    } else if let Some(id) = element.attr("id") {
        let id = u32::from(parse_pugi_u16(id));
        if border_ids.contains(&id) {
            Some(AutoBorderRef::Id(id))
        } else {
            warnings.push(format!("\nCould not find border id {id}"));
            None
        }
    } else {
        warnings.push("\nMissing tag id for border node".into());
        None
    }
}

fn parse_specific_case(element: &XmlElement) -> SpecificCase {
    let mut case = SpecificCase::default();
    for section in &element.children {
        match section.name.to_ascii_lowercase().as_str() {
            "conditions" => {
                for condition in &section.children {
                    match condition.name.to_ascii_lowercase().as_str() {
                        "match_border" => {
                            if let (Some(id), Some(edge)) =
                                (condition.attr_u32("id"), condition.attr("edge"))
                            {
                                case.matches.push(SpecificMatch::Border {
                                    id,
                                    edge: BorderAlignment::from_edge(edge),
                                });
                            }
                        }
                        "match_group" => {
                            if let (Some(group), Some(edge)) =
                                (condition.attr_u32("group"), condition.attr("edge"))
                            {
                                let edge = BorderAlignment::from_edge(edge);
                                case.match_group = group;
                                case.group_match_alignment = edge;
                                case.matches.push(SpecificMatch::Group { group, edge });
                            }
                        }
                        "match_item" => {
                            if let Some(id) = condition.attr_u32("id") {
                                case.match_group = 0;
                                case.matches.push(SpecificMatch::Item(id));
                            }
                        }
                        _ => {}
                    }
                }
            }
            "actions" => {
                for action in &section.children {
                    match action.name.to_ascii_lowercase().as_str() {
                        "replace_border" => {
                            if let (Some(id), Some(edge), Some(with)) = (
                                action.attr_u32("id"),
                                action.attr("edge"),
                                action.attr_u32("with"),
                            ) {
                                case.to_replace = Some(SpecificReplace::Border {
                                    id,
                                    edge: BorderAlignment::from_edge(edge),
                                });
                                case.with_id = with;
                            }
                        }
                        "replace_item" => {
                            if let (Some(id), Some(with)) =
                                (action.attr_u32("id"), action.attr_u32("with"))
                            {
                                case.to_replace = Some(SpecificReplace::Item(id));
                                case.with_id = with;
                            }
                        }
                        "delete_borders" => case.delete_all = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    case
}

fn parse_border(element: &XmlElement, inline: bool, warnings: &mut Vec<String>) -> BorderDef {
    let id = element.attr_u32("id").unwrap_or_default();
    BorderDef {
        id,
        // `group` is a `uint16_t` field; a present attribute reads
        // even when unparsable (0).
        group: element
            .attr("group")
            .map(|value| u32::from(parse_pugi_u16(value))),
        optional: element.attr("type") == Some("optional"),
        // Only an inline definition carries a ground equivalent
        // (the `AutoBorder` constructor argument); a top-level
        // `<border ground_equivalent>` attribute is never read.
        ground_equivalent: inline
            .then(|| element.attr_u32("ground_equivalent"))
            .flatten(),
        // Any child with `item`+`edge` attributes, as
        // `AutoBorder::load` reads them; the item id truncates to
        // `uint16_t`, id 0 is dropped with a warning, and an
        // unknown edge keeps the entry (alignment `None`) so the
        // item still registers as a border piece.
        items: element
            .children
            .iter()
            .filter_map(|item| {
                let item_id = parse_pugi_u16(item.attr("item")?);
                let edge = item.attr("edge")?;
                if item_id == 0 {
                    warnings.push(format!("Invalid item ID 0 for border {id}"));
                    return None;
                }
                Some((BorderAlignment::from_edge(edge), u32::from(item_id)))
            })
            .collect(),
    }
}

/// An attribute read the way `loadBrush` reads item ids:
/// `as_uint()` truncated into a `uint16_t`. A present but
/// unparsable attribute reads as 0, as pugixml's does.
fn attr_u16_truncated(element: &XmlElement, name: &str) -> Option<u16> {
    element
        .attr(name)
        .map(|_| element.attr_u32(name).unwrap_or_default() as u16)
}

/// `Tileset::loadCategory` + `TilesetCategory::loadBrush` for one
/// `<tileset>` node. `known_brushes` is what `getBrush` could find
/// when the tileset started loading; creature sections extend it
/// as their brushes construct. Warnings carry the original's
/// wording; unknown monster/NPC types cannot warn here (no
/// creature database at materials load — the palettes resolve and
/// drop those names instead).
fn parse_tileset(
    element: &XmlElement,
    known_brushes: &mut Vec<String>,
    warnings: &mut Vec<String>,
) -> Tileset {
    let mut tileset = Tileset {
        name: element.attr("name").unwrap_or_default().to_owned(),
        ..Tileset::default()
    };
    for child in &element.children {
        // Section names normalize as in the original
        // (`Tileset::loadCategory`): `terrain_and_raw` loads into
        // terrain and raw, `doodad_and_raw` into doodad and raw
        // (the shipped Corpses tileset is one big
        // `<doodad_and_raw>` item list), `items_and_raw` into items
        // and raw. Every section may carry both `<brush name>` and
        // `<item id/fromid/toid>` entries, in node order — the
        // monsters/npcs sections too: after their creature loop,
        // the generic `loadBrush` loop still runs over their
        // children, so a `<brush>`/`<item>` there lands in the
        // monster/NPC category.
        let section = child.name.to_ascii_lowercase();
        let categories: &[TilesetCategoryType] = match section.as_str() {
            "terrain" => &[TilesetCategoryType::Terrain],
            "doodad" => &[TilesetCategoryType::Doodad],
            "items" => &[TilesetCategoryType::Item],
            "raw" => &[TilesetCategoryType::Raw],
            "terrain_and_raw" => &[TilesetCategoryType::Terrain, TilesetCategoryType::Raw],
            "doodad_and_raw" => &[TilesetCategoryType::Doodad, TilesetCategoryType::Raw],
            "items_and_raw" => &[TilesetCategoryType::Item, TilesetCategoryType::Raw],
            "monsters" => {
                for monster in child.children_named("monster") {
                    match monster.attr("name") {
                        Some(name) => {
                            tileset.monster_names.push(name.to_owned());
                            known_brushes.push(name.to_owned());
                        }
                        None => warnings
                            .push("Couldn't read monster name tag of monster tileset".to_owned()),
                    }
                }
                &[TilesetCategoryType::Monster]
            }
            "npcs" => {
                for npc in child.children_named("npc") {
                    match npc.attr("name") {
                        Some(name) => {
                            tileset.npc_names.push(name.to_owned());
                            known_brushes.push(name.to_owned());
                        }
                        None => {
                            warnings.push("Couldn't read npc name tag of npc tileset".to_owned())
                        }
                    }
                }
                &[TilesetCategoryType::Npc]
            }
            _ => continue,
        };
        for node in &child.children {
            // `TilesetCategory::loadBrush`: `after` names the brush
            // to insert behind; `afteritem` names it by item id
            // (the original resolves the raw brush's display name,
            // which needs the item database; matching the item
            // entry itself lands in the same place, and a present
            // `afteritem` overrides `after` whenever its type
            // exists — unknowable here, so it always overrides).
            let after_name = node.attr("after").map(str::to_owned);
            // `afteritem` overrides `after` only when its type
            // exists; id 0 never does.
            let after_item = attr_u16_truncated(node, "afteritem").filter(|id| *id != 0);
            let entries: Vec<TilesetEntry> = match node.name.to_ascii_lowercase().as_str() {
                "brush" => match node.attr("name") {
                    Some(name) => {
                        // One warning per category the section loads
                        // into: the `*_and_raw` sections run
                        // `loadBrush` twice.
                        if !known_brushes.iter().any(|known| known == name) {
                            for _ in categories {
                                warnings.push(format!("Brush \"{name}\" doesn't exist."));
                            }
                        }
                        vec![TilesetEntry::Brush(name.to_owned())]
                    }
                    // No name attribute: silently skipped.
                    None => continue,
                },
                "item" => {
                    let (from, to) = match attr_u16_truncated(node, "id") {
                        Some(id) => (id, id),
                        None => {
                            let from = match attr_u16_truncated(node, "fromid") {
                                Some(from) => from,
                                None => {
                                    for _ in categories {
                                        warnings.push("Couldn't read raw ids.".to_owned());
                                    }
                                    0
                                }
                            };
                            let to = attr_u16_truncated(node, "toid")
                                .unwrap_or_default()
                                .max(from);
                            (from, to)
                        }
                    };
                    if to != 0
                        && categories.iter().any(|category| {
                            !matches!(
                                category,
                                TilesetCategoryType::Monster | TilesetCategoryType::Npc
                            )
                        })
                    {
                        tileset.item_ranges.push((u32::from(from), u32::from(to)));
                    }
                    let entries: Vec<TilesetEntry> = (from..=to)
                        .filter(|id| *id != 0)
                        .map(TilesetEntry::Item)
                        .collect();
                    if let Some(TilesetEntry::Item(last)) = entries.last() {
                        tileset.previous_id = *last as i16;
                    }
                    entries
                }
                _ => continue,
            };
            if entries.is_empty() {
                continue;
            }
            for category in categories {
                match category {
                    TilesetCategoryType::Terrain => {
                        if let [TilesetEntry::Brush(name)] = entries.as_slice() {
                            tileset.terrain_brushes.push(name.clone());
                        }
                        insert_tileset_entries(
                            &mut tileset.terrain_entries,
                            &entries,
                            after_name.as_deref(),
                            after_item,
                        );
                    }
                    TilesetCategoryType::Doodad => {
                        if let [TilesetEntry::Brush(name)] = entries.as_slice() {
                            tileset.doodad_brushes.push(name.clone());
                        }
                        insert_tileset_entries(
                            &mut tileset.doodad_entries,
                            &entries,
                            after_name.as_deref(),
                            after_item,
                        );
                    }
                    TilesetCategoryType::Item => insert_tileset_entries(
                        &mut tileset.item_entries,
                        &entries,
                        after_name.as_deref(),
                        after_item,
                    ),
                    TilesetCategoryType::Raw => insert_tileset_entries(
                        &mut tileset.raw_entries,
                        &entries,
                        after_name.as_deref(),
                        after_item,
                    ),
                    other => insert_other_tileset_entries(
                        &mut tileset.other_entries,
                        *other,
                        &entries,
                        after_name.as_deref(),
                        after_item,
                    ),
                }
            }
        }
    }
    tileset
}

/// Whether a list entry is the `after`/`afteritem` anchor
/// `loadBrush` inserts behind: the first entry whose brush name
/// matches. A raw entry's brush name is `"{id} - {item name}"`
/// (plus a hook suffix), so an `after` starting `"{id} - "` anchors
/// behind it; `afteritem` anchors behind that item's entry and
/// overrides `after`.
fn is_tileset_anchor(
    entry: &TilesetEntry,
    after_name: Option<&str>,
    after_item: Option<u16>,
) -> bool {
    match (entry, after_item) {
        (TilesetEntry::Item(id), Some(after)) => *id == after,
        (_, Some(_)) => false,
        (TilesetEntry::Brush(name), None) => after_name == Some(name.as_str()),
        (TilesetEntry::Item(id), None) => {
            after_name.is_some_and(|after| after.starts_with(&format!("{id} - ")))
        }
    }
}

/// Insert entries behind the `after`/`afteritem` anchor (first
/// match), or append when there is no anchor or it is not found —
/// `TilesetCategory::loadBrush`'s insert position.
fn insert_tileset_entries(
    list: &mut Vec<TilesetEntry>,
    entries: &[TilesetEntry],
    after_name: Option<&str>,
    after_item: Option<u16>,
) {
    let position = list
        .iter()
        .position(|entry| is_tileset_anchor(entry, after_name, after_item))
        .map_or(list.len(), |index| index + 1);
    for (offset, entry) in entries.iter().enumerate() {
        list.insert(position + offset, entry.clone());
    }
}

/// The same insertion into a runtime-only category, whose entries
/// share `other_entries` with the other such categories: the
/// anchor search stays inside the category, appending goes to the
/// end (which preserves the category's own order).
fn insert_other_tileset_entries(
    list: &mut Vec<(TilesetCategoryType, TilesetEntry)>,
    category: TilesetCategoryType,
    entries: &[TilesetEntry],
    after_name: Option<&str>,
    after_item: Option<u16>,
) {
    let position = list
        .iter()
        .position(|(kind, entry)| {
            *kind == category && is_tileset_anchor(entry, after_name, after_item)
        })
        .map_or(list.len(), |index| index + 1);
    for (offset, entry) in entries.iter().enumerate() {
        list.insert(position + offset, (category, entry.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(xml: &[u8]) -> MaterialsDatabase {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("rme-materials-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("brushs.xml"),
            br#"<materials>
                <border id="1"><borderitem edge="n" item="4530"/></border>
                <border id="2" group="1">
                    <borderitem edge="n" item="4531"/>
                    <borderitem edge="cnw" item="4535"/>
                    <borderitem edge="cnw" item="4536"/>
                </border>
                <border id="120"><borderitem edge="n" item="4532"/></border>
                <brush name="earth" type="ground"><item id="103" chance="1"/></brush>
                <brush name="sea" type="ground"><item id="104" chance="1"/></brush>
                <brush name="grass" type="ground"/>
                <brush name="grass" type="ground" lookid="4515" z-order="3200">
                    <item id="4515" chance="2500"/>
                    <item id="4526" chance="25"/>
                    <item id="9999" chance="0"/>
                    <border align="outer" id="2"/>
                    <border align="inner" to="none" id="1"/>
                    <border align="inner" to="sea" ground_equivalent="231">
                        <borderitem edge="n" item="4621"/>
                        <specific>
                            <conditions>
                                <match_item id="4621"/>
                                <match_border id="2" edge="e"/>
                            </conditions>
                            <actions><replace_item id="4621" with="4661"/></actions>
                        </specific>
                    </border>
                    <optional id="120"/>
                    <friend name="earth"/>
                </brush>
                <brush name="stairs" type="ground"><item id="469" chance="1"/><enemy name="all"/></brush>
                <border id="2"><borderitem edge="n" item="1"/></border>
                <tileset name="Grounds">
                    <terrain><brush name="grass"/></terrain>
                    <items><item fromid="100" toid="102"/></items>
                    <doodad_and_raw><item id="269"/><item fromid="276" toid="279"/></doodad_and_raw>
                </tileset>
            </materials>"#,
        )
        .unwrap();
        std::fs::write(dir.join("materials.xml"), xml).unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        database
    }

    #[test]
    fn brush_construction_records_load_order() {
        let database = load(
            br#"<materials>
              <brush name="grass" type="ground"/>
              <brush name="grass" type="wall"/>
              <brush name="odd" type="bogus"/>
              <brush name="odd" type="doodad"/>
              <brush name="case" type="Ground"/>
              <tileset name="T">
                <terrain><brush name="grass"/><item fromid="100" toid="102"/></terrain>
                <monsters><monster name="Rat"/><item id="2148"/></monsters>
                <npcs><npc name="Cipfried"/></npcs>
                <bogus><item id="999"/></bogus>
              </tileset>
            </materials>"#,
        );
        assert_eq!(
            database.brush_construction,
            vec![
                BrushConstruction::Brush {
                    name: "grass".to_owned(),
                    kind: "ground".to_owned(),
                },
                BrushConstruction::Brush {
                    name: "odd".to_owned(),
                    kind: "doodad".to_owned(),
                },
                BrushConstruction::TilesetBrush("grass".to_owned()),
                BrushConstruction::RawRange { from: 100, to: 102 },
                BrushConstruction::Monster("Rat".to_owned()),
                BrushConstruction::RawRange {
                    from: 2148,
                    to: 2148,
                },
                BrushConstruction::Npc("Cipfried".to_owned()),
            ]
        );
    }

    #[test]
    fn unserialize_brush_and_border_match_original() {
        let database = load(
            br#"<materials>
              <brush type="ground"><item id="1" chance="1"/></brush>
              <brush name="all" type="ground"><item id="1" chance="1"/></brush>
              <brush name="none" type="ground"/>
              <brush name="" type="ground"><item id="7" chance="1"/></brush>
              <brush name="odd"><item id="1" chance="1"/></brush>
              <brush name="odd" type="bogus"><item id="2" chance="1"/></brush>
              <brush name="odd" type="ground" lookid="99"/>
              <brush name="later" type="ground">
                <item id="3" chance="1"/><friend name="odd"/><friend name="Odd"/>
                <friend name="future"/><enemy name="all"/>
              </brush>
              <brush name="future" type="ground"><item id="4" chance="1"/></brush>
              <brush name="wallone" type="wall">
                <friend name="all"/><enemy name="odd"/>
                <railing name="later"/>
                <wall type="horizontal"><item id="5" chance="1"/></wall>
              </brush>
              <border><borderitem edge="n" item="1"/></border>
              <border id="5"><borderitem edge="n" item="1"/></border>
              <border id="5"><borderitem edge="n" item="2"/></border>
            </materials>"#,
        );
        // Missing/reserved names and missing/unknown types construct
        // nothing; the empty name is a real brush, and `odd` is
        // constructed fresh by its third node (childless, so even
        // its lookid is not loaded).
        let names: Vec<&str> = database
            .brushes
            .iter()
            .map(|brush| brush.name.as_str())
            .collect();
        assert_eq!(names, ["", "odd", "later", "future", "wallone"]);
        assert_eq!(database.brush("").unwrap().items[0].id, 7);
        let odd = database.brush("odd").unwrap();
        assert!(odd.items.is_empty() && odd.look_id.is_none());
        // Friends resolve at load: `odd` counts, the differently
        // cased and not-yet-defined names warn and drop; the
        // enemy-of-all node flips hate, so nobody is a friend.
        let later = database.brush("later").unwrap();
        assert!(later.hate_friends);
        assert!(!later.friend_of("odd"));
        assert!(!later.friend_of("future"));
        // A wall never gets the `all` friend, ignores `enemy`, and
        // a railing must already be a wall brush.
        let wallone = database.brush("wallone").unwrap();
        assert!(wallone.friends.is_empty() && !wallone.hate_friends);
        assert_eq!(wallone.railing, None);
        // Border without id loads nothing; duplicate keeps first.
        assert_eq!(database.borders.len(), 1);
        assert_eq!(
            database.border(5).unwrap().item_for(BorderAlignment::North),
            Some(1)
        );
        assert_eq!(
            database.warnings,
            vec![
                "Brush node without name.",
                "Using reserved brushname \"all\".",
                "Using reserved brushname \"none\".",
                "Couldn't read brush type",
                "Unknown brush type bogus",
                "Errors while loading brush \"later\"",
                "Brush 'Odd' is not defined.",
                "Brush 'future' is not defined.",
                "Errors while loading brush \"wallone\"",
                "Wall brush railing: 'later' is not a wall brush.",
                "Couldn't read border id node",
                "Border ID 5 already exists",
            ]
        );
    }

    #[test]
    fn brush_enums_match_original_discriminants() {
        // brush_enums.h BorderType: border/carpet, wall and table
        // meanings share one C++ enum with overlapping values.
        let border = [
            BorderAlignment::None,
            BorderAlignment::North,
            BorderAlignment::East,
            BorderAlignment::South,
            BorderAlignment::West,
            BorderAlignment::NorthwestCorner,
            BorderAlignment::NortheastCorner,
            BorderAlignment::SouthwestCorner,
            BorderAlignment::SoutheastCorner,
            BorderAlignment::NorthwestDiagonal,
            BorderAlignment::NortheastDiagonal,
            BorderAlignment::SoutheastDiagonal,
            BorderAlignment::SouthwestDiagonal,
        ];
        for (value, alignment) in border.into_iter().enumerate() {
            assert_eq!(alignment as usize, value);
            assert_eq!(BorderAlignment::from_value(value as u8), alignment);
        }
        assert_eq!(CarpetAlignment::Center as u8, 13);
        for (value, alignment) in WallAlignment::ALL.into_iter().enumerate() {
            assert_eq!(alignment as usize, value);
        }
        for (value, alignment) in TableAlignment::ALL.into_iter().enumerate() {
            assert_eq!(alignment as usize, value);
        }
        // DoorType is sequential from WALL_UNDEFINED.
        let doors = [
            DoorKind::Undefined,
            DoorKind::Archway,
            DoorKind::Normal,
            DoorKind::Locked,
            DoorKind::Quest,
            DoorKind::Magic,
            DoorKind::Window,
            DoorKind::HatchWindow,
        ];
        for (value, kind) in doors.into_iter().enumerate() {
            assert_eq!(kind as usize, value);
        }
        // TileAlignement neighbour bits, in doBorders order.
        let tile_masks: Vec<u32> = TileAlignment::ALL.iter().map(|a| a.mask()).collect();
        assert_eq!(tile_masks, [1, 2, 4, 8, 16, 32, 64, 128]);
        // WALLTILE_* order is north, west, east, south.
        let wall_masks: Vec<usize> = WallTileAlignment::ALL.iter().map(|a| a.mask()).collect();
        assert_eq!(wall_masks, [1, 2, 4, 8]);
        assert_eq!(WallTileAlignment::West.mask(), 2);
        assert_eq!(WallTileAlignment::East.mask(), 4);
    }

    #[test]
    fn parses_and_merges_brush_border_tileset() {
        let database =
            load(br#"<materials><metaitem id="80"/><include file="brushs.xml"/></materials>"#);
        assert_eq!(database.files_loaded, 2);
        assert_eq!(database.metaitem_ids, vec![80]);
        // Forward declaration + definition merge into one brush.
        assert_eq!(database.brushes.len(), 4);
        let grass = database.brush("grass").unwrap();
        assert_eq!(grass.z_order, Some(3200));
        assert_eq!(grass.items.len(), 3);
        // Cumulative-chance picking: roll in 1..=total, chance-0 items
        // never picked, roll == total falls back to the first item.
        assert_eq!(grass.pick_item(1), Some(4515));
        assert_eq!(grass.pick_item(2499), Some(4515));
        assert_eq!(grass.pick_item(2500), Some(4526));
        assert_eq!(grass.pick_item(2525), Some(4515));
        assert!(grass.has_outer_border());
        assert!(grass.has_inner_zilch_border());
        assert!(grass.has_outer_zilch_border()); // via optional border
        assert_eq!(grass.optional_border, Some(AutoBorderRef::Id(120)));
        assert!(grass.friend_of("earth"));
        assert!(!grass.friend_of("sea"));
        let inline = &grass.borders[2];
        assert_eq!(inline.to, BorderTarget::Brush("sea".into()));
        assert_eq!(inline.specific_cases.len(), 1);
        assert_eq!(inline.specific_cases[0].with_id, 4661);
        // Enemy-of-all: friend of nobody.
        let stairs = database.brush("stairs").unwrap();
        assert!(!stairs.friend_of("grass"));
        // Duplicate border id rejected; later edge entries overwrite.
        assert_eq!(database.borders.len(), 3);
        assert_eq!(
            database
                .border(2)
                .unwrap()
                .item_for(BorderAlignment::NorthwestCorner),
            Some(4536)
        );
        assert_eq!(database.tilesets[0].terrain_brushes, vec!["grass"]);
        // `doodad_and_raw` item entries land in item_ranges too
        // (the shipped Corpses tileset is only that section).
        assert_eq!(
            database.tilesets[0].item_ranges,
            vec![(100, 102), (269, 269), (276, 279)]
        );
    }

    #[test]
    fn add_to_tileset_creates_flags_and_duplicates() {
        use crate::items::ItemType;
        let mut database = load(
            br#"<materials>
                <tileset name="Beta"><raw><item id="100"/></raw></tileset>
                <tileset name="Alpha"><terrain><item id="101"/></terrain></tileset>
            </materials>"#,
        );
        let mut items = ItemDatabase::default();
        for (id, metaitem) in [(100, false), (101, false), (102, true), (103, false)] {
            items.insert(ItemType {
                id,
                name: format!("item {id}"),
                is_metaitem: metaitem,
                ..ItemType::default()
            });
        }
        // Unknown item: no tileset created, nothing changed.
        assert_eq!(
            database.add_to_tileset(&mut items, "New", 999, TilesetCategoryType::Raw),
            AddToTilesetOutcome::UnknownItem
        );
        assert_eq!(database.tilesets.len(), 2);
        // Metaitem: tileset created, no entry, flags untouched.
        assert_eq!(
            database.add_to_tileset(&mut items, "New", 102, TilesetCategoryType::Terrain),
            AddToTilesetOutcome::MetaItem {
                created_tileset: true
            }
        );
        let new = database.tilesets.iter().find(|t| t.name == "New").unwrap();
        assert!(new.terrain_entries.is_empty());
        assert!(!items.get(102).unwrap().has_raw);
        // Normal add appends (duplicates too) and flags the type out
        // of Others; the second add sees in_other_tileset and only
        // appends.
        assert_eq!(
            database.add_to_tileset(&mut items, "New", 103, TilesetCategoryType::Terrain),
            AddToTilesetOutcome::Added {
                created_tileset: false
            }
        );
        assert!(items.get(103).unwrap().has_raw);
        assert!(items.get(103).unwrap().in_other_tileset);
        database.add_to_tileset(&mut items, "Beta", 103, TilesetCategoryType::Raw);
        let beta = database.tilesets.iter().find(|t| t.name == "Beta").unwrap();
        assert_eq!(
            beta.raw_entries,
            [TilesetEntry::Item(100), TilesetEntry::Item(103)]
        );
        // Runtime-only category collects in other_entries.
        database.add_to_tileset(&mut items, "Beta", 100, TilesetCategoryType::House);
        let beta = database.tilesets.iter().find(|t| t.name == "Beta").unwrap();
        assert_eq!(
            beta.category_entries(TilesetCategoryType::House),
            [&TilesetEntry::Item(100)]
        );
        // Name order; category filter keeps only non-empty lists.
        assert_eq!(database.tileset_names(None), ["Alpha", "Beta", "New"]);
        assert_eq!(
            database.tileset_names(Some(TilesetCategoryType::Raw)),
            ["Beta"]
        );
        assert_eq!(
            database.tileset_names(Some(TilesetCategoryType::Terrain)),
            ["Alpha", "New"]
        );
        // modify() is the caller's call, as in the original.
        assert!(!database.modified);
        database.modify(true);
        assert!(database.modified);
        // The added entry exports with its tileset.
        let xml = database.export_tilesets_xml(&|_| true, &[]);
        assert!(xml.contains("<tileset name=\"New\">"));
        assert!(xml.contains("<item id=\"103\"/>"));
    }

    #[test]
    fn export_tilesets_xml_categories_others_and_after() {
        let database = load(
            br#"<materials>
                <brush name="grass" type="ground"/>
                <brush name="earth" type="ground"/>
                <brush name="corpse" type="doodad"/>
                <tileset name="Zeta">
                    <terrain><brush name="grass"/><brush name="missing"/><item id="100"/></terrain>
                    <doodad_and_raw><brush name="corpse"/><item fromid="269" toid="270"/></doodad_and_raw>
                    <items><item id="200"/><item id="999"/></items>
                    <monsters><monster name="Rat"/></monsters>
                </tileset>
                <tileset name="Alpha">
                    <terrain><brush name="grass"/><brush name="earth" after="grass"/></terrain>
                </tileset>
                <tileset name="Alpha"><raw><item id="300"/></raw></tileset>
                <tileset name="Empty"><monsters><monster name="Rat"/></monsters></tileset>
            </materials>"#,
        );
        // Duplicate tileset names merged at load, as the original.
        assert_eq!(database.tilesets.len(), 3);
        let xml = database.export_tilesets_xml(&|id| id != 999, &[400, 401]);
        // Name order (Alpha, Zeta), category order doodad/items/raw/
        // terrain, unknown brush and unknown item dropped, Others
        // (raw only) and the monster-only tileset skipped.
        assert_eq!(
            xml,
            "<materials>\n\
             \t<tileset name=\"Alpha\">\n\
             \t\t<raw>\n\t\t\t<item id=\"300\"/>\n\t\t</raw>\n\
             \t\t<terrain>\n\t\t\t<brush name=\"grass\"/>\n\t\t\t<brush name=\"earth\"/>\n\t\t</terrain>\n\
             \t</tileset>\n\
             \t<tileset name=\"Zeta\">\n\
             \t\t<doodad>\n\t\t\t<brush name=\"corpse\"/>\n\t\t\t<item id=\"269\"/>\n\t\t\t<item id=\"270\"/>\n\t\t</doodad>\n\
             \t\t<items>\n\t\t\t<item id=\"200\"/>\n\t\t</items>\n\
             \t\t<raw>\n\t\t\t<brush name=\"corpse\"/>\n\t\t\t<item id=\"269\"/>\n\t\t\t<item id=\"270\"/>\n\t\t</raw>\n\
             \t\t<terrain>\n\t\t\t<brush name=\"grass\"/>\n\t\t\t<item id=\"100\"/>\n\t\t</terrain>\n\
             \t</tileset>\n\
             </materials>\n"
        );
        // `after` insertion: earth lands behind grass even when the
        // section lists it first via a second section.
        let database = load(
            br#"<materials>
                <brush name="a" type="ground"/><brush name="b" type="ground"/><brush name="c" type="ground"/>
                <tileset name="T"><terrain>
                    <brush name="a"/><brush name="c"/><brush name="b" after="a"/>
                </terrain></tileset>
            </materials>"#,
        );
        assert_eq!(
            database.tilesets[0].terrain_entries,
            [
                TilesetEntry::Brush("a".into()),
                TilesetEntry::Brush("b".into()),
                TilesetEntry::Brush("c".into())
            ]
        );
    }

    #[test]
    fn tileset_load_category_warnings_truncation_and_anchors() {
        let database = load(
            br#"<materials>
                <brush name="grass" type="ground"/>
                <tileset><terrain><brush name="grass"/></terrain></tileset>
                <tileset name="T">
                    <terrain>
                        <brush name="grass"/>
                        <brush name="later"/>
                        <brush/>
                        <item id="70000"/>
                        <item fromid="100" toid="65537"/>
                        <item toid="103"/>
                        <item/>
                    </terrain>
                    <doodad_and_raw><brush name="ghost"/><item/></doodad_and_raw>
                    <monsters>
                        <monster name="Rat"/><monster/>
                        <brush name="grass"/><item id="2148"/>
                    </monsters>
                    <npcs><npc name="Cipfried"/><npc/></npcs>
                    <bogus><item id="999"/></bogus>
                </tileset>
                <brush name="later" type="ground"/>
            </materials>"#,
        );
        // The nameless tileset is skipped whole; warnings carry the
        // original wording and order, doubled where `*_and_raw`
        // runs `loadBrush` twice. A brush defined after its
        // tileset warns (and its entry is kept, dropped later at
        // export/palette resolution).
        assert_eq!(database.tilesets.len(), 1);
        assert_eq!(
            database.warnings,
            [
                "Couldn't read tileset name",
                "Brush \"later\" doesn't exist.",
                "Couldn't read raw ids.",
                "Couldn't read raw ids.",
                "Brush \"ghost\" doesn't exist.",
                "Brush \"ghost\" doesn't exist.",
                "Couldn't read raw ids.",
                "Couldn't read raw ids.",
                "Couldn't read monster name tag of monster tileset",
                "Couldn't read npc name tag of npc tileset",
            ]
        );
        let tileset = &database.tilesets[0];
        // Ids truncate to uint16 before expanding: 70000 -> 4464,
        // toid 65537 -> 1 so the range collapses to 100, and a
        // missing fromid expands 0..=toid (0 itself skipped).
        let mut expected = vec![
            TilesetEntry::Brush("grass".into()),
            TilesetEntry::Brush("later".into()),
            TilesetEntry::Item(4464),
            TilesetEntry::Item(100),
        ];
        expected.extend((1..=103).map(TilesetEntry::Item));
        assert_eq!(tileset.terrain_entries, expected);
        // Ranges from the monsters section do not mark raw types.
        assert_eq!(tileset.item_ranges, [(4464, 4464), (100, 100), (0, 103)]);
        // The generic loop still loads brush/item children of the
        // monsters section into the monster category.
        assert_eq!(tileset.monster_names, ["Rat"]);
        assert_eq!(tileset.npc_names, ["Cipfried"]);
        assert_eq!(
            tileset.category_entries(TilesetCategoryType::Monster),
            [
                &TilesetEntry::Brush("grass".into()),
                &TilesetEntry::Item(2148)
            ]
        );
        // previousId: last item node expanded (the monsters one).
        assert_eq!(tileset.previous_id, 2148);
        // containsBrush by entry/name/item, across categories.
        assert!(tileset.contains_brush_name("grass"));
        assert!(tileset.contains_brush_name("Rat"));
        assert!(tileset.contains_item(2148));
        assert!(!tileset.contains_item(999));
        assert!(!TilesetCategoryType::Terrain.is_trivial());
        assert!(TilesetCategoryType::Raw.is_trivial());
        assert!(TilesetCategoryType::Item.is_trivial());
        // clear() empties every category, keeps name/previousId.
        let mut cleared = tileset.clone();
        cleared.clear();
        assert!(cleared.terrain_entries.is_empty());
        assert!(cleared.monster_names.is_empty());
        assert!(cleared.other_entries.is_empty());
        assert_eq!(cleared.previous_id, 2148);

        // Anchors: `afteritem` overrides `after`; `after` can name
        // a raw entry by its "{id} - {name}" brush name.
        let database = load(
            br#"<materials>
                <brush name="a" type="ground"/><brush name="b" type="ground"/>
                <tileset name="T"><terrain>
                    <brush name="a"/><item id="100"/>
                    <brush name="b" after="a" afteritem="100"/>
                    <item id="101" after="100 - gold coin"/>
                </terrain></tileset>
            </materials>"#,
        );
        assert_eq!(
            database.tilesets[0].terrain_entries,
            [
                TilesetEntry::Brush("a".into()),
                TilesetEntry::Item(100),
                TilesetEntry::Item(101),
                TilesetEntry::Brush("b".into()),
            ]
        );
        // previousId wraps past 32767 into int16.
        let database = load(
            br#"<materials><tileset name="T"><raw><item id="40000"/></raw></tileset></materials>"#,
        );
        assert_eq!(database.tilesets[0].previous_id, 40000u16 as i16);
    }

    #[test]
    fn parses_wall_brush_pieces_doors_railing_redirect() {
        let database = load(
            br#"<materials>
                <brush name="stone railing" type="wall"><wall type="horizontal"><item id="1" chance="1"/></wall></brush>
                <brush name="framework wall" type="wall"><wall type="horizontal"><item id="2" chance="1"/></wall></brush>
                <brush name="wooden wall" type="wall"><wall type="horizontal"><item id="3" chance="1"/></wall></brush>
                <brush name="stone wall" type="wall" server_lookid="1295">
                    <railing name="stone railing"/>
                    <friend name="framework wall" redirect="true"/>
                    <friend name="wooden wall" redirect="true"/>
                    <wall type="horizontal">
                        <item id="1295" chance="500"/>
                        <item id="1297" chance="0"/>
                        <door id="6251" type="normal" open="false"/>
                        <door id="1738" type="window"/>
                        <door id="999" type="any" open="true" hate="true"/>
                    </wall>
                    <wall type="corner"><item id="1298" chance="1000"/></wall>
                    <wall type="sideways"><item id="1" chance="1"/></wall>
                    <alternate><item id="6280" chance="10"/></alternate>
                </brush>
            </materials>"#,
        );
        let wall = database.brush("stone wall").unwrap();
        assert!(wall.is_wall() && !wall.is_wall_decoration());
        assert_eq!(wall.railing.as_deref(), Some("stone railing"));
        // First redirect wins; the second is a warning.
        assert_eq!(wall.redirect.as_deref(), Some("framework wall"));
        assert!(wall.friend_of("framework wall"));
        assert_eq!(
            wall.wall_items,
            vec![
                (
                    WallAlignment::Horizontal,
                    BrushItem {
                        id: 1295,
                        chance: 500
                    }
                ),
                (
                    WallAlignment::Horizontal,
                    BrushItem {
                        id: 1297,
                        chance: 0
                    }
                ),
                (
                    WallAlignment::NorthwestDiagonal,
                    BrushItem {
                        id: 1298,
                        chance: 1000
                    }
                ),
            ]
        );
        // normal + window (open defaults true) + `any` expanded to 7.
        assert_eq!(wall.wall_doors.len(), 9);
        assert_eq!(wall.wall_doors[0].kind, DoorKind::Normal);
        assert!(!wall.wall_doors[0].open);
        assert_eq!(wall.wall_doors[1].kind, DoorKind::Window);
        assert!(wall.wall_doors[1].open);
        assert!(wall.wall_doors[2..]
            .iter()
            .all(|door| door.hate && door.open));
        assert!(database
            .warnings
            .iter()
            .any(|warning| warning.contains("more than one redirect")));
        assert!(database
            .warnings
            .iter()
            .any(|warning| warning.contains("Unknown wall alignment")));
    }
    #[test]
    fn parses_carpet_and_table_pieces() {
        let database = load(
            br#"<materials>
                <brush name="ice floe" type="carpet">
                    <carpet align="n" id="7147"/>
                    <carpet align="center"><item id="7145" chance="10"/><item id="7146"/></carpet>
                    <carpet align="sideways" id="1"/>
                    <carpet id="2"/>
                    <carpet align="e" id="70000"/>
                    <carpet align="s"><item id="-1" chance="99999999999999999999"/></carpet>
                </brush>
                <brush name="log" type="table">
                    <table align="north"><item id="3930" chance="10"/></table>
                    <table align="alone"><item id="3923"/></table>
                    <table align="diagonal"><item id="1" chance="1"/></table>
                </brush>
            </materials>"#,
        );
        let carpet = database.brush("ice floe").unwrap();
        assert!(carpet.is_carpet());
        // Local-id form is chance 1; the item without chance is skipped.
        assert_eq!(
            carpet.carpet_items,
            vec![
                (
                    CarpetAlignment::North,
                    BrushItem {
                        id: 7147,
                        chance: 1
                    },
                    true
                ),
                (
                    CarpetAlignment::Center,
                    BrushItem {
                        id: 7145,
                        chance: 10
                    },
                    false
                ),
                // Local id is as_uint truncated to uint16; item id
                // is as_int truncated likewise, chance as_int
                // clamped on overflow.
                (
                    CarpetAlignment::East,
                    BrushItem {
                        id: 4464,
                        chance: 1
                    },
                    true
                ),
                (
                    CarpetAlignment::South,
                    BrushItem {
                        id: 65535,
                        chance: i32::MAX
                    },
                    false
                ),
            ]
        );
        assert!(database
            .warnings
            .contains(&"Invalid alignment of carpet node\n".to_owned()));
        assert!(database
            .warnings
            .contains(&"Could not read alignment tag of carpet node\n".to_owned()));
        assert!(database
            .warnings
            .contains(&"Could not read chance tag of item node\n".to_owned()));
        let table = database.brush("log").unwrap();
        assert!(table.is_table());
        assert_eq!(
            table.table_items,
            vec![
                (
                    TableAlignment::NorthEnd,
                    BrushItem {
                        id: 3930,
                        chance: 10
                    }
                ),
                (
                    TableAlignment::Alone,
                    BrushItem {
                        id: 3923,
                        chance: 0
                    }
                ),
            ]
        );
        assert_eq!(
            database
                .warnings
                .iter()
                .filter(|warning| warning.contains("alignment") || warning.contains("align"))
                .count(),
            3
        );
    }
    #[test]
    fn table_load_truncates_ids_and_keeps_signed_chance() {
        // `TableBrush::load`: id is as_uint truncated to uint16_t
        // (70000 -> 4464, -1 -> 65535, 65536 -> 0 aborting the rest
        // of that block only), chance is as_int (signed, prefix).
        let database = load(
            br#"<materials>
                <brush name="log" type="table">
                    <table align="north">
                        <item id="70000" chance="-5"/>
                        <item id="-1" chance="10x"/>
                        <item id="65536" chance="10"/>
                        <item id="111" chance="10"/>
                    </table>
                    <table align="alone"><item id="222"/></table>
                    <table align=""><item id="333"/></table>
                </brush>
            </materials>"#,
        );
        let table = database.brush("log").unwrap();
        assert_eq!(
            table.table_items,
            vec![
                (
                    TableAlignment::NorthEnd,
                    BrushItem {
                        id: 4464,
                        chance: -5
                    }
                ),
                (
                    TableAlignment::NorthEnd,
                    BrushItem {
                        id: 65535,
                        chance: 10
                    }
                ),
                (TableAlignment::Alone, BrushItem { id: 222, chance: 0 }),
            ]
        );
    }
    #[test]
    fn parses_doodad_alternatives_composites_and_flags() {
        let database = load(
            br#"<materials>
                <brush name="ice hut" type="doodad" server_lookid="6756" draggable="true"
                       on_blocking="true" thickness="12/100">
                    <composite chance="10">
                        <tile x="0" y="0"><item id="6752"/></tile>
                        <tile x="1" y="1" z="-1"><item id="6754" count="3"/><item id="0"/></tile>
                        <tile x="40000" y="0"><item id="1"/></tile>
                        <tile y="0"><item id="2"/></tile>
                    </composite>
                    <item id="6756" chance="5"/>
                    <item id="6757"/>
                    <item chance="5"/>
                </brush>
                <brush name="hanging ice" type="doodad" on_duplicate="true" thickness="13">
                    <item id="6950" chance="1"/>
                    <alternate><item id="6951" chance="10"/></alternate>
                    <alternate><item id="6952" chance="10"/></alternate>
                </brush>
                <brush name="ramp" type="doodad" one_size="true" redo_borders="false"
                       reborder="true" remove_optional_border="true">
                    <item id="1957" chance="1"/>
                </brush>
            </materials>"#,
        );
        let hut = database.brush("ice hut").unwrap();
        assert!(hut.is_doodad());
        assert_eq!(hut.server_look_id, Some(6756));
        assert!(hut.draggable && hut.on_blocking && !hut.on_duplicate);
        assert_eq!((hut.thickness, hut.thickness_ceiling), (12, 100));
        // No <alternate>: one alternative holds composite + singles;
        // chance-less and id-less singles are warnings, dropped.
        assert_eq!(hut.doodad_alternatives.len(), 1);
        let alternative = &hut.doodad_alternatives[0];
        assert_eq!(alternative.single_chance(), 5);
        assert_eq!(alternative.composite_chance(), 10);
        assert_eq!(alternative.total_chance(), 15);
        assert!(alternative.owns_item(6754) && alternative.owns_item(6756));
        let composite = &alternative.composite_items[0];
        // Out-of-range and x-less tiles dropped, id-0 item dropped.
        assert_eq!(composite.tiles.len(), 2);
        assert_eq!(composite.tiles[1].offset, (1, 1, -1));
        assert_eq!(composite.tiles[1].items[0].count, 3);
        // Top-level item lands in the LAST alternative, as in the
        // original, even though it precedes the <alternate> blocks.
        // Thickness without a slash leaves both values at 0.
        let ice = database.brush("hanging ice").unwrap();
        assert_eq!((ice.thickness, ice.thickness_ceiling), (0, 0));
        assert_eq!(ice.doodad_alternatives.len(), 2);
        assert_eq!(ice.doodad_alternatives[0].single_items.len(), 1);
        assert_eq!(
            ice.doodad_alternatives[1]
                .single_items
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![6952, 6950]
        );
        // redo_borders="false" beats reborder="true"; the
        // remove_optional_border warning fires.
        let ramp = database.brush("ramp").unwrap();
        assert!(ramp.one_size && !ramp.redo_borders && ramp.remove_optional_border);
        assert_eq!(
            database
                .warnings
                .iter()
                .filter(|warning| warning.contains("doodad")
                    || warning.contains("composite")
                    || warning.contains("remove_optional_border"))
                .count(),
            5
        );
    }

    #[test]
    fn doodad_load_reads_attributes_like_pugixml() {
        let database = load(
            br#"<materials>
                <brush name="odd" type="doodad" lookid="70000" server_lookid="junk"
                       remove_optional_border="true">
                    <item id="65537" chance="9999999999" count="70000"/>
                    <item id="6756abc" chance="5" count="junk" subtype="7"/>
                    <item id="65536" chance="5"/>
                    <composite chance="-3">
                        <tile x="1" y="2" z="9"><item id="10"/></tile>
                        <tile x="9999999999" y="0"><item id="11"/></tile>
                    </composite>
                </brush>
            </materials>"#,
        );
        let odd = database.brush("odd").unwrap();
        // lookid truncates to uint16, a present unparsable
        // server_lookid still overwrites (reads 0).
        assert_eq!(odd.look_id, Some(4464));
        assert_eq!(odd.server_look_id, Some(0));
        let alternative = &odd.doodad_alternatives[0];
        // id 65537 truncates to 1, chance clamps to i32::MAX,
        // count truncates to uint16; prefix id parses, a present
        // unparsable count beats subtype and reads 0; id 65536
        // truncates to 0 and creates nothing.
        assert_eq!(
            alternative.single_items,
            vec![
                DoodadItem {
                    id: 1,
                    count: 4464,
                    chance: i32::MAX
                },
                DoodadItem {
                    id: 6756,
                    count: 0,
                    chance: 5
                },
            ]
        );
        // Both composite tiles are out of range (z, then clamped x).
        assert!(alternative.composite_items[0].tiles.is_empty());
        assert_eq!(
            database.warnings,
            vec![
                "Errors while loading brush \"odd\"",
                "remove_optional_border will not work without redo_borders\n",
                "Can't create item from doodad item node.",
                "Invalid range of z value on composite tile node.",
                "Invalid range of x value on composite tile node.",
            ]
        );
    }

    #[test]
    fn creature_tileset_groups_and_monster_search() {
        use crate::creatures::CreatureKind;
        let mut database = load(
            br#"<materials>
                <tileset name="Monsters"><monsters>
                    <monster name="rat"/><monster name="Unknown"/>
                </monsters></tileset>
                <tileset name="Custom"><monsters>
                    <monster name="Dragon"/>
                </monsters><npcs><npc name="Cipfried"/></npcs></tileset>
                <tileset name="Guards"><npcs><npc name="guard"/></npcs></tileset>
            </materials>"#,
        );
        let mut monsters = CreatureDatabase::new(CreatureKind::Monster);
        for (name, folder) in [
            ("Rat", "animals"),
            ("Cave Rat", "animals"),
            ("Dragon", "dragons_and_wyrms"),
            ("Demon", "others"),
            ("Orshabaal", ""),
            ("Hydra", "monsters"),
        ] {
            monsters.add_missing(name);
            monsters.get_mut(name).unwrap().folder = folder.to_owned();
        }
        let groups = database.monster_tileset_groups(&monsters);
        let summary: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|group| {
                (
                    group.label.as_str(),
                    group.names.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                // All first, case-insensitive display order.
                (
                    "All",
                    vec!["Cave Rat", "Demon", "Dragon", "Hydra", "Orshabaal", "Rat"]
                ),
                ("Animals", vec!["Cave Rat", "Rat"]),
                ("Dragons and wyrms", vec!["Dragon"]),
                // XML entries of "Monsters" survive and merge with
                // the monsters folder; Custom's XML list is cleared.
                ("Monsters", vec!["Hydra", "Rat"]),
            ]
        );

        // Importing a new monster registers it in the "Monsters"
        // group (duplicating an XML entry, as the original's
        // brushlist push does); a folder named "all" yields a
        // second group labelled "All" next to the synthetic one.
        monsters.add_missing("Snake");
        monsters.get_mut("Snake").unwrap().folder = "all".to_owned();
        database.register_imported_monsters(&["Rat".to_owned(), "Snake".to_owned()]);
        let groups = database.monster_tileset_groups(&monsters);
        let labels: Vec<&str> = groups.iter().map(|group| group.label.as_str()).collect();
        assert_eq!(
            labels,
            ["All", "All", "Animals", "Dragons and wyrms", "Monsters"]
        );
        assert_eq!(groups[1].names, ["Snake"]);
        assert_eq!(groups[4].names, ["Hydra", "Rat", "Rat", "Snake"]);
        // Registering into a materials set without a "Monsters"
        // tileset creates it instead of dereferencing null.
        let mut bare = MaterialsDatabase::default();
        bare.register_imported_monsters(&["Rat".to_owned()]);
        assert_eq!(bare.tilesets.len(), 1);
        assert_eq!(bare.tilesets[0].monster_names, ["Rat"]);

        let mut npcs = CreatureDatabase::new(CreatureKind::Npc);
        for name in ["Cipfried", "Guard", "Banker"] {
            npcs.add_missing(name);
        }
        let groups = database.npc_tileset_groups(&npcs);
        let summary: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|group| {
                (
                    group.label.as_str(),
                    group.names.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("Custom", vec!["Cipfried"]),
                ("Guards", vec!["Guard"]),
                // Claimed NPCs stay out of the synthetic group.
                ("NPCs", vec!["Banker"]),
            ]
        );
        // No materials at all: All / NPCs still exist, even empty.
        let empty = MaterialsDatabase::default();
        assert_eq!(empty.monster_tileset_groups(&monsters)[0].label, "All");
        assert_eq!(
            empty.npc_tileset_groups(&npcs),
            [CreatureTilesetGroup {
                label: "NPCs".to_owned(),
                names: vec!["Banker".into(), "Cipfried".into(), "Guard".into()],
            }]
        );

        // Search: regex over the lower-cased name, substring
        // fallback for patterns that do not compile.
        assert!(monster_name_matches("Cave Rat", ""));
        assert!(monster_name_matches("Cave Rat", "^cave"));
        assert!(monster_name_matches("Cave Rat", "rat$"));
        assert!(!monster_name_matches("Cave Rat", "^rat"));
        assert!(monster_name_matches("Dragon Lord", "dragon|demon"));
        assert!(monster_name_matches("Dragon Lord", "dra.*lord"));
        assert!(monster_name_matches("Rat", "r[aeiou]t"));
        assert!(!monster_name_matches("Rat", "r[^aeiou]t"));
        assert!(monster_name_matches("Rat2", r"rat\d"));
        assert!(monster_name_matches("Orc", "or{1}c"));
        assert!(!monster_name_matches("Orc", "or{2}c"));
        assert!(monster_name_matches("Acolyte", "(ac)+olyte"));
        assert!(monster_name_matches("Rat (boss)", "rat ("));
        assert!(!monster_name_matches("Rat", "["));
    }

    #[test]
    fn materials_audit_quirks() {
        // Invalid root loads nothing; a missing include warns twice
        // (the second with the original's empty sub-error tail); a
        // repeated include loads again.
        let database = load(
            br#"<materials>
                <include file="brushs.xml"/><include file="brushs.xml"/>
                <include file="nope.xml"/>
            </materials>"#,
        );
        assert_eq!(database.files_loaded, 3);
        assert_eq!(database.brush("grass").unwrap().items.len(), 6);
        assert!(database
            .warnings
            .contains(&"Could not open nope.xml (file not found or syntax error)".to_owned()));
        assert!(database
            .warnings
            .contains(&"Error while loading file \"nope.xml\": ".to_owned()));
        let database = load(br#"<Materials><brush name="x" type="ground"/></Materials>"#);
        assert!(database.brushes.is_empty());
        assert_eq!(database.warnings, ["materials.xml: Invalid rootheader."]);

        // Attribute names are case-sensitive; ground item id 0
        // aborts the load; randomize zeroed by an itemless first
        // definition is not restored by a later one; a lookid-only
        // wall redefinition drops the server look id; unknown
        // border/to references drop their blocks; clear_borders
        // keeps the sticky flags.
        let database = load(
            br#"<materials>
                <brush NAME="caps" type="ground"><item id="1" chance="1"/></brush>
                <brush name="abort" type="ground">
                    <item id="10" chance="1"/><item chance="1"/><item id="11" chance="1"/>
                </brush>
                <brush name="rand" type="ground" randomize="true"><friend name="abort"/></brush>
                <brush name="rand" type="ground"><item id="12" chance="5"/></brush>
                <brush name="wallone" type="wall" server_lookid="100">
                    <wall type="vertical"><item id="20" chance="1"/></wall>
                </brush>
                <brush name="wallone" type="wall" lookid="55">
                    <wall type="vertical"><item id="21" chance="1"/></wall>
                </brush>
                <brush name="bord" type="ground">
                    <item id="30" chance="1"/>
                    <border align="outer" id="999"/>
                    <border align="inner" to="ghost" ground_equivalent="30">
                        <borderitem edge="n" item="31"/>
                    </border>
                    <optional id="888"/>
                </brush>
                <border id="7"><borderitem edge="n" item="40"/></border>
                <brush name="cleared" type="ground">
                    <item id="50" chance="1"/><border align="outer" id="7"/>
                </brush>
                <brush name="cleared" type="ground"><clear_borders/></brush>
            </materials>"#,
        );
        assert!(database.brush("caps").is_none());
        assert_eq!(database.brush("abort").unwrap().items.len(), 1);
        assert!(!database.brush("rand").unwrap().randomize);
        let wallone = database.brush("wallone").unwrap();
        assert_eq!(wallone.look_id, Some(55));
        assert_eq!(wallone.server_look_id, None);
        let bord = database.brush("bord").unwrap();
        assert!(bord.borders.is_empty() && bord.optional_border.is_none());
        let cleared = database.brush("cleared").unwrap();
        assert!(cleared.borders.is_empty() && cleared.has_outer_border());
        for warning in [
            "\nInvalid item id 0",
            "\nCould not find border id 999",
            "To brush ghost doesn't exist.",
            "\nCould not find border id 888",
        ] {
            assert!(
                database
                    .warnings
                    .iter()
                    .any(|entry| entry.contains(warning)),
                "missing warning {warning:?} in {:?}",
                database.warnings
            );
        }

        // Export: XML Others is cleared before refilling (raw-only,
        // so skipped), a category filtered to empty self-closes,
        // and afteritem="0" does not override `after`.
        let database = load(
            br#"<materials>
                <brush name="grass" type="ground"/>
                <tileset name="Others"><terrain><brush name="grass"/></terrain></tileset>
                <tileset name="T">
                    <terrain><brush name="grass"/><brush name="missing" afteritem="0" after="grass"/></terrain>
                    <doodad><brush name="missing"/></doodad>
                </tileset>
            </materials>"#,
        );
        let xml = database.export_tilesets_xml(&|_| true, &[400]);
        assert!(!xml.contains("Others"), "{xml}");
        assert!(xml.contains("\t\t<doodad />\n"), "{xml}");
        let terrain = &database.tilesets[1].terrain_entries;
        assert_eq!(
            terrain.as_slice(),
            [
                TilesetEntry::Brush("grass".into()),
                TilesetEntry::Brush("missing".into())
            ]
        );
    }
}
