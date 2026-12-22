//! LZMA1 (`.lzma` "alone") encoder with the exact stream parameters
//! the original asks liblzma for in `compressLzmaRaw`
//! (`iomap_otbm.cpp`): lc=3, lp=0, pb=2, 8 MiB dictionary, unknown
//! unpacked size with an end marker. The original's match finder is
//! liblzma's hc3 (nice_len 16, depth 4, fast mode); this is a hash
//! chain finder with the same nice length, so the compressed bytes
//! differ from liblzma's but decode to the same data under any
//! LZMA1 decoder — which is all the format promises (the asset
//! filename hash is over the *uncompressed* BMP, so names match).
//!
//! `lzma-rs` only ships a literal-only encoder, which would inflate
//! a mostly-sea minimap chunk instead of shrinking it by orders of
//! magnitude, hence this module. Decoding stays with `lzma-rs`.

/// Dictionary size written to the header (`CyclopediaLzmaDictionarySize`).
pub const DICT_SIZE: u32 = 8 * 1024 * 1024;
/// Properties byte for lc=3, lp=0, pb=2: `((pb * 5 + lp) * 9 + lc)`.
pub const PROPERTIES: u8 = (2 * 5) * 9 + 3; // lp = 0

const MAX_LEN: usize = 273;
/// `nice_len` from the original's liblzma options.
const NICE_LEN: usize = 16;
const HASH_BITS: u32 = 16;
const HASH_SIZE: usize = 1 << HASH_BITS;
/// Chain walks per position; deeper than liblzma's depth=4 because
/// our chains are single-hash (hc3 walks three hash tables).
const MAX_CHAIN: usize = 32;

struct RangeEncoder {
    out: Vec<u8>,
    low: u64,
    range: u32,
    cache: u8,
    cache_size: u64,
}

impl RangeEncoder {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            low: 0,
            range: 0xFFFF_FFFF,
            cache: 0,
            cache_size: 1,
        }
    }

    fn shift_low(&mut self) {
        if self.low < 0xFF00_0000 || (self.low >> 32) != 0 {
            let carry = (self.low >> 32) as u8;
            let mut temp = self.cache;
            loop {
                self.out.push(temp.wrapping_add(carry));
                temp = 0xFF;
                self.cache_size -= 1;
                if self.cache_size == 0 {
                    break;
                }
            }
            self.cache = (self.low >> 24) as u8;
        }
        self.cache_size += 1;
        self.low = (self.low & 0x00FF_FFFF) << 8;
    }

    fn normalize(&mut self) {
        if self.range < 0x0100_0000 {
            self.range <<= 8;
            self.shift_low();
        }
    }

    fn encode_bit(&mut self, prob: &mut u16, bit: bool) {
        let bound = (self.range >> 11) * u32::from(*prob);
        if bit {
            self.low += u64::from(bound);
            self.range -= bound;
            *prob -= *prob >> 5;
        } else {
            self.range = bound;
            *prob += (0x800 - *prob) >> 5;
        }
        self.normalize();
    }

    fn encode_direct_bits(&mut self, value: u32, count: u32) {
        for i in (0..count).rev() {
            self.range >>= 1;
            if (value >> i) & 1 != 0 {
                self.low += u64::from(self.range);
            }
            self.normalize();
        }
    }

    /// Bit tree, most significant bit first; `probs[0]` is unused.
    fn encode_bit_tree(&mut self, probs: &mut [u16], bits: u32, value: u32) {
        let mut node = 1usize;
        for i in (0..bits).rev() {
            let bit = (value >> i) & 1 != 0;
            self.encode_bit(&mut probs[node], bit);
            node = (node << 1) | usize::from(bit);
        }
    }

    /// Reverse bit tree (least significant bit first) at `offset`.
    fn encode_reverse_bit_tree(&mut self, probs: &mut [u16], offset: usize, bits: u32, value: u32) {
        let mut node = 1usize;
        for i in 0..bits {
            let bit = (value >> i) & 1 != 0;
            self.encode_bit(&mut probs[offset + node], bit);
            node = (node << 1) | usize::from(bit);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift_low();
        }
        self.out
    }
}

#[derive(Clone)]
struct LenCoder {
    choice: u16,
    choice2: u16,
    low: [[u16; 8]; 4],
    mid: [[u16; 8]; 4],
    high: [u16; 256],
}

impl LenCoder {
    fn new() -> Self {
        Self {
            choice: 0x400,
            choice2: 0x400,
            low: [[0x400; 8]; 4],
            mid: [[0x400; 8]; 4],
            high: [0x400; 256],
        }
    }

    /// `symbol` is `len - 2`, in `0..=271`.
    fn encode(&mut self, rc: &mut RangeEncoder, pos_state: usize, symbol: u32) {
        if symbol < 8 {
            rc.encode_bit(&mut self.choice, false);
            rc.encode_bit_tree(&mut self.low[pos_state], 3, symbol);
        } else if symbol < 16 {
            rc.encode_bit(&mut self.choice, true);
            rc.encode_bit(&mut self.choice2, false);
            rc.encode_bit_tree(&mut self.mid[pos_state], 3, symbol - 8);
        } else {
            rc.encode_bit(&mut self.choice, true);
            rc.encode_bit(&mut self.choice2, true);
            rc.encode_bit_tree(&mut self.high, 8, symbol - 16);
        }
    }
}

struct Probs {
    is_match: [u16; 192],
    is_rep: [u16; 12],
    is_rep_g0: [u16; 12],
    is_rep_g1: [u16; 12],
    is_rep_g2: [u16; 12],
    is_rep_long: [u16; 192],
    pos_slot: [[u16; 64]; 4],
    pos_encoders: [u16; 115],
    align: [u16; 16],
    literal: [[u16; 0x300]; 8],
    len: LenCoder,
    rep_len: LenCoder,
}

impl Probs {
    fn new() -> Self {
        Self {
            is_match: [0x400; 192],
            is_rep: [0x400; 12],
            is_rep_g0: [0x400; 12],
            is_rep_g1: [0x400; 12],
            is_rep_g2: [0x400; 12],
            is_rep_long: [0x400; 192],
            pos_slot: [[0x400; 64]; 4],
            pos_encoders: [0x400; 115],
            align: [0x400; 16],
            literal: [[0x400; 0x300]; 8],
            len: LenCoder::new(),
            rep_len: LenCoder::new(),
        }
    }
}

fn hash4(data: &[u8], pos: usize) -> usize {
    let value = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
    (value.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

fn match_len(data: &[u8], pos: usize, dist: usize, max: usize) -> usize {
    let mut len = 0;
    while len < max && data[pos + len] == data[pos + len - dist] {
        len += 1;
    }
    len
}

/// Compress `input` as a complete LZMA-Alone stream (13-byte
/// header, raw LZMA1, end marker), byte-compatible with the
/// payload the original builds in `encodeCipLzmaAsset`.
pub fn compress_lzma_alone(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() / 2 + 64);
    out.push(PROPERTIES);
    out.extend_from_slice(&DICT_SIZE.to_le_bytes());
    out.extend_from_slice(&[0xFF; 8]);

    let mut rc = RangeEncoder::new();
    let mut probs = Probs::new();
    let mut state = 0usize;
    let mut reps = [0usize; 4]; // distance - 1
    let mut head = vec![usize::MAX; HASH_SIZE];
    let mut prev = vec![usize::MAX; input.len()];

    let insert = |head: &mut Vec<usize>, prev: &mut Vec<usize>, pos: usize| {
        if pos + 4 <= input.len() {
            let hash = hash4(input, pos);
            prev[pos] = head[hash];
            head[hash] = pos;
        }
    };

    let mut pos = 0usize;
    while pos < input.len() {
        let pos_state = pos & 3;
        let max_len = MAX_LEN.min(input.len() - pos);

        // Best match: rep distances first (cheapest to encode),
        // then the hash chain.
        let mut best_len = 0usize;
        let mut best_dist = 0usize; // actual distance
        let mut best_rep: Option<usize> = None;
        if pos > 0 && max_len >= 2 {
            for (index, &rep) in reps.iter().enumerate() {
                let dist = rep + 1;
                if dist > pos {
                    continue;
                }
                let len = match_len(input, pos, dist, max_len);
                if len >= 2 && len > best_len {
                    best_len = len;
                    best_dist = dist;
                    best_rep = Some(index);
                    if len >= NICE_LEN {
                        break;
                    }
                }
            }
        }
        if best_len < NICE_LEN && max_len >= 4 {
            let mut candidate = head[hash4(input, pos)];
            let mut chain = MAX_CHAIN;
            while candidate != usize::MAX && chain > 0 {
                let dist = pos - candidate;
                if dist > DICT_SIZE as usize {
                    break;
                }
                // Quick reject: the byte that would extend the
                // current best must match.
                if best_len == 0
                    || (pos + best_len < input.len()
                        && input[candidate + best_len] == input[pos + best_len])
                {
                    let len = match_len(input, pos, dist, max_len);
                    if len >= 4 && len > best_len {
                        best_len = len;
                        best_dist = dist;
                        best_rep = None;
                        if len >= NICE_LEN {
                            break;
                        }
                    }
                }
                candidate = prev[candidate];
                chain -= 1;
            }
        }
        // A fresh distance needs a longer match to pay for its slot
        // encoding; a rep match of 2 already pays.
        let use_match = match best_rep {
            Some(_) => best_len >= 2,
            None => best_len >= 4,
        };

        if !use_match {
            rc.encode_bit(&mut probs.is_match[(state << 4) + pos_state], false);
            let prev_byte = if pos == 0 { 0 } else { input[pos - 1] };
            let lit_state = usize::from(prev_byte >> 5);
            let byte = input[pos];
            let lit = &mut probs.literal[lit_state];
            if state >= 7 {
                let mut match_byte = input[pos - reps[0] - 1];
                let mut node = 1usize;
                loop {
                    let match_bit = usize::from(match_byte >> 7);
                    match_byte <<= 1;
                    let bit = (byte >> (7 - (node.ilog2() as u8))) & 1 != 0;
                    rc.encode_bit(&mut lit[((1 + match_bit) << 8) + node], bit);
                    node = (node << 1) | usize::from(bit);
                    if match_bit != usize::from(bit) || node >= 0x100 {
                        break;
                    }
                }
                while node < 0x100 {
                    let bit = (byte >> (7 - (node.ilog2() as u8))) & 1 != 0;
                    rc.encode_bit(&mut lit[node], bit);
                    node = (node << 1) | usize::from(bit);
                }
            } else {
                let mut node = 1usize;
                while node < 0x100 {
                    let bit = (byte >> (7 - (node.ilog2() as u8))) & 1 != 0;
                    rc.encode_bit(&mut lit[node], bit);
                    node = (node << 1) | usize::from(bit);
                }
            }
            state = if state < 4 {
                0
            } else if state < 10 {
                state - 3
            } else {
                state - 6
            };
            insert(&mut head, &mut prev, pos);
            pos += 1;
            continue;
        }

        rc.encode_bit(&mut probs.is_match[(state << 4) + pos_state], true);
        if let Some(index) = best_rep {
            rc.encode_bit(&mut probs.is_rep[state], true);
            if index == 0 {
                rc.encode_bit(&mut probs.is_rep_g0[state], false);
                rc.encode_bit(
                    &mut probs.is_rep_long[(state << 4) + pos_state],
                    best_len > 1,
                );
                if best_len == 1 {
                    state = if state < 7 { 9 } else { 11 };
                    insert(&mut head, &mut prev, pos);
                    pos += 1;
                    continue;
                }
            } else {
                rc.encode_bit(&mut probs.is_rep_g0[state], true);
                if index == 1 {
                    rc.encode_bit(&mut probs.is_rep_g1[state], false);
                } else {
                    rc.encode_bit(&mut probs.is_rep_g1[state], true);
                    rc.encode_bit(&mut probs.is_rep_g2[state], index == 3);
                }
                let dist = reps[index];
                for i in (0..index).rev() {
                    reps[i + 1] = reps[i];
                }
                reps[0] = dist;
            }
            probs
                .rep_len
                .encode(&mut rc, pos_state, (best_len - 2) as u32);
            state = if state < 7 { 8 } else { 11 };
        } else {
            rc.encode_bit(&mut probs.is_rep[state], false);
            reps[3] = reps[2];
            reps[2] = reps[1];
            reps[1] = reps[0];
            reps[0] = best_dist - 1;
            let symbol = (best_len - 2) as u32;
            probs.len.encode(&mut rc, pos_state, symbol);
            state = if state < 7 { 7 } else { 10 };
            encode_distance(&mut rc, &mut probs, symbol, best_dist - 1);
        }
        for skipped in pos..pos + best_len {
            insert(&mut head, &mut prev, skipped);
        }
        pos += best_len;
    }

    // End marker: a new-distance match with distance 0xFFFFFFFF.
    let pos_state = pos & 3;
    rc.encode_bit(&mut probs.is_match[(state << 4) + pos_state], true);
    rc.encode_bit(&mut probs.is_rep[state], false);
    probs.len.encode(&mut rc, pos_state, 0);
    encode_distance(&mut rc, &mut probs, 0, 0xFFFF_FFFF);

    out.extend_from_slice(&rc.finish());
    out
}

fn encode_distance(rc: &mut RangeEncoder, probs: &mut Probs, len_symbol: u32, dist: usize) {
    let len_state = (len_symbol as usize).min(3);
    let slot = if dist < 2 {
        dist as u32
    } else {
        let top = dist.ilog2();
        2 * top + ((dist >> (top - 1)) & 1) as u32
    };
    rc.encode_bit_tree(&mut probs.pos_slot[len_state], 6, slot);
    if slot < 4 {
        return;
    }
    let num_direct = (slot >> 1) - 1;
    let base = ((2 | (slot & 1)) as usize) << num_direct;
    let footer = (dist - base) as u32;
    if slot < 14 {
        rc.encode_reverse_bit_tree(
            &mut probs.pos_encoders,
            base - slot as usize,
            num_direct,
            footer,
        );
    } else {
        rc.encode_direct_bits(footer >> 4, num_direct - 4);
        rc.encode_reverse_bit_tree(&mut probs.align, 0, 4, footer & 0xF);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(input: &[u8]) -> Vec<u8> {
        let compressed = compress_lzma_alone(input);
        assert_eq!(compressed[0], PROPERTIES);
        assert_eq!(&compressed[1..5], &DICT_SIZE.to_le_bytes());
        assert_eq!(&compressed[5..13], &[0xFF; 8]);
        let mut reader = std::io::BufReader::new(&compressed[..]);
        let mut out = Vec::new();
        lzma_rs::lzma_decompress(&mut reader, &mut out).unwrap();
        assert_eq!(out, input);
        compressed
    }

    #[test]
    fn empty_and_tiny() {
        roundtrip(b"");
        roundtrip(b"a");
        roundtrip(b"ab");
        roundtrip(b"aaaa");
        roundtrip(b"abcabcabcabcabcabc");
    }

    #[test]
    fn repetitive_bmp_like() {
        // Sea-coloured BGRA pixels, like a minimap chunk.
        let mut input = Vec::new();
        for _ in 0..65_536 {
            input.extend_from_slice(&[153, 102, 51, 255]);
        }
        let compressed = roundtrip(&input);
        assert!(
            compressed.len() < input.len() / 100,
            "compressed {} vs {}",
            compressed.len(),
            input.len()
        );
    }

    #[test]
    fn pseudo_random_and_text() {
        let mut state = 0x1234_5678u32;
        let mut random = Vec::new();
        for _ in 0..50_000 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            random.push((state >> 24) as u8);
        }
        roundtrip(&random);
        let text = "the quick brown fox jumps over the lazy dog. ".repeat(2_000);
        let compressed = roundtrip(text.as_bytes());
        assert!(compressed.len() < text.len() / 4);
        // Mixed: random head, long repeat, rep-distance reuse.
        let mut mixed = random[..5_000].to_vec();
        mixed.extend_from_slice(&[7u8; 10_000]);
        mixed.extend_from_slice(&random[..5_000]);
        mixed.extend_from_slice(b"pattern-pattern-pattern");
        roundtrip(&mixed);
    }

    #[test]
    fn match_at_end_of_input() {
        // Regression: quick-reject must not read past the end when
        // the best rep match already reaches EOF.
        let mut input = Vec::new();
        for i in 0..512 * 512u32 {
            if i % 97 != 0 {
                input.extend_from_slice(&[153, 102, 51, 255]);
            } else {
                input.extend_from_slice(&[(i % 251) as u8, 40, 200, 255]);
            }
        }
        input.extend_from_slice(b"hello hello hello world world");
        roundtrip(&input);
    }

    #[test]
    fn far_distance() {
        // A match ~200 KB back exercises direct-bits + align slots.
        let mut input = Vec::new();
        let mut state = 99u32;
        for _ in 0..200_000 {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            input.push((state >> 16) as u8);
        }
        let head = input[..1_000].to_vec();
        input.extend_from_slice(&head);
        roundtrip(&input);
    }
}
