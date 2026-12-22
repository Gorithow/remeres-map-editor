//! Neighbour-mask shape tables for the carpet and table brushes,
//! generated from `CarpetBrush::init()` / `TableBrush::init()` in the
//! original `brush_tables.cpp` (all 256 masks each; mask bits are
//! NW, N, NE, W, E, SW, S, SE in that order).
//!
//! Values are `CarpetAlignment` / `TableAlignment` discriminants from
//! `rme-data`.

/// `CarpetBrush::carpet_types`: same-brush neighbour mask -> piece
/// alignment (1..=13; 13 is the centre piece).
pub const CARPET_TYPES: [u8; 256] = [
    13, 13, 13, 5, 6, 1, 6, 1, 13, 4, 5, 5, 13, 13, 5, 5, 13, 6, 6, 6, 6, 6, 6, 6, 13, 1, 1, 1, 1,
    1, 1, 1, 7, 4, 7, 6, 6, 5, 6, 1, 7, 7, 5, 5, 7, 13, 5, 5, 13, 13, 6, 6, 13, 6, 6, 6, 7, 13, 13,
    13, 13, 13, 13, 1, 7, 5, 13, 5, 6, 1, 6, 1, 7, 4, 4, 5, 7, 5, 5, 1, 8, 8, 2, 2, 8, 8, 2, 2, 3,
    3, 13, 13, 3, 3, 13, 1, 7, 7, 7, 4, 7, 13, 13, 4, 7, 7, 4, 4, 7, 7, 4, 4, 8, 8, 2, 13, 8, 8, 2,
    2, 3, 3, 13, 13, 3, 3, 13, 9, 8, 5, 8, 5, 2, 1, 6, 1, 3, 5, 5, 5, 2, 1, 5, 5, 3, 8, 6, 6, 2, 2,
    6, 6, 3, 3, 1, 1, 2, 1, 1, 1, 3, 13, 3, 4, 13, 13, 6, 1, 7, 4, 5, 5, 7, 4, 5, 5, 8, 8, 6, 6, 2,
    2, 6, 6, 3, 3, 1, 1, 3, 13, 13, 1, 8, 8, 2, 13, 8, 8, 2, 2, 7, 7, 4, 4, 7, 7, 4, 4, 8, 8, 2, 2,
    8, 8, 2, 2, 3, 3, 13, 13, 3, 3, 13, 10, 3, 3, 13, 4, 3, 13, 2, 13, 7, 7, 4, 4, 7, 7, 4, 4, 8,
    8, 2, 2, 8, 8, 2, 2, 3, 3, 13, 12, 3, 3, 11, 13,
];

/// `TableBrush::table_types`: same-brush neighbour mask -> piece
/// alignment (0..=6).
pub const TABLE_TYPES: [u8; 256] = [
    6, 6, 1, 6, 6, 6, 6, 6, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    6, 6, 1, 6, 6, 6, 6, 6, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    0, 0, 5, 0, 0, 0, 0, 0, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    6, 6, 1, 6, 6, 6, 6, 6, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    6, 6, 1, 6, 6, 6, 6, 6, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    6, 6, 1, 6, 6, 6, 6, 6, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    6, 6, 1, 6, 6, 6, 6, 6, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    6, 6, 1, 6, 6, 6, 6, 6, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
];

#[cfg(test)]
mod tests {
    use super::{CARPET_TYPES, TABLE_TYPES};

    /// FNV-1a 64 over the entry bytes, computed from the
    /// `CarpetBrush::init()` / `TableBrush::init()` assignments in
    /// the original `brush_tables.cpp` (all 256 masks each,
    /// entry-for-entry).
    fn fnv1a(entries: &[u8; 256]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &byte in entries {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    #[test]
    fn carpet_and_table_types_match_original_tables() {
        assert_eq!(fnv1a(&CARPET_TYPES), 0x29c8_9820_94bc_dacb);
        assert_eq!(fnv1a(&TABLE_TYPES), 0x0c8c_05ab_d5fd_321b);
        // Spot entries: isolated and fully surrounded carpets are
        // centre pieces; a table with only a north neighbour is its
        // south end, north+south is the vertical middle.
        assert_eq!(CARPET_TYPES[0], 13);
        assert_eq!(CARPET_TYPES[0xff], 13);
        assert_eq!(TABLE_TYPES[0], 6);
        assert_eq!(TABLE_TYPES[0b0000_0010], 1);
        assert_eq!(TABLE_TYPES[0b0100_0010], 5);
    }
}
