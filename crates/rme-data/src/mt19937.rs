//! `std::mt19937` plus the libstdc++ implementations of
//! `std::uniform_int_distribution`, `std::uniform_real_distribution<float>`
//! and `std::shuffle`, as used by `common.cpp` (`uniform_random`, feeding
//! the sprite `Animator` in `graphics.cpp`) and by
//! `lua_api_geo.cpp` / `lua_api_algo.cpp`. It lives in `rme-data` so the
//! animator, `rme-editor::common` and `rme-lua` (which re-exports this
//! module) all draw from the one port.
//!
//! The C++ standard fixes the mt19937 engine sequence but leaves the
//! distributions and `std::shuffle` implementation-defined, so a build
//! of the original against MSVC's STL would produce different seeded
//! output. libstdc++ is the reference here, consistent with the
//! FastNoiseLite verification in `fast_noise`; the unit tests below
//! embed values produced by a g++ 13.3 reference program exercising
//! the same `<random>` / `<algorithm>` calls.

/// `std::mt19937`: Mersenne Twister with the standard parameters
/// (state 624, period parameter 397, tempering as in the original
/// paper). Seeding is the single-value `seed(result_type)` form the
/// original uses (`std::mt19937 rng(seed)` with an `int` seed, which
/// converts to `uint32_t`).
#[derive(Debug, Clone)]
pub struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    pub fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1812433253u32
                .wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        // Index past the end forces a twist on the first draw, as in
        // libstdc++'s seeding.
        Self { state, index: 624 }
    }

    fn twist(&mut self) {
        const MATRIX_A: u32 = 0x9908_b0df;
        const UPPER_MASK: u32 = 0x8000_0000;
        const LOWER_MASK: u32 = 0x7fff_ffff;
        for i in 0..624 {
            let x = (self.state[i] & UPPER_MASK) | (self.state[(i + 1) % 624] & LOWER_MASK);
            let mut xa = x >> 1;
            if x & 1 != 0 {
                xa ^= MATRIX_A;
            }
            self.state[i] = self.state[(i + 397) % 624] ^ xa;
        }
        self.index = 0;
    }

    pub fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            self.twist();
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// Lemire's nearly-divisionless downscaling, libstdc++'s
    /// `_S_nd<uint64_t>` for a 32-bit engine: an unbiased value in
    /// `[0, range)`. Consumes at least one draw even for `range == 1`.
    fn lemire(&mut self, range: u32) -> u32 {
        let mut product = u64::from(self.next_u32()) * u64::from(range);
        let mut low = product as u32;
        if low < range {
            let threshold = range.wrapping_neg() % range;
            while low < threshold {
                product = u64::from(self.next_u32()) * u64::from(range);
                low = product as u32;
            }
        }
        (product >> 32) as u32
    }

    /// `std::uniform_int_distribution<int>(a, b)(rng)`. The full
    /// `[INT_MIN, INT_MAX]` range takes libstdc++'s equal-range path
    /// (raw draw plus `a`, wrapping); everything else downscales via
    /// Lemire. `a > b` is undefined in the original (assert in debug
    /// builds); the wrapping arithmetic below mirrors what libstdc++
    /// computes in a release build.
    pub fn uniform_int(&mut self, a: i32, b: i32) -> i32 {
        let urange = (b as u32).wrapping_sub(a as u32);
        let ret = if urange == u32::MAX {
            self.next_u32()
        } else {
            self.lemire(urange + 1)
        };
        ret.wrapping_add(a as u32) as i32
    }

    /// `uniform_random(min, max)` from `common.cpp`: equal bounds
    /// return without drawing (unlike a raw
    /// `uniform_int_distribution`, which still consumes a draw for a
    /// single-value range), reversed bounds are swapped, and the
    /// result is uniform over the inclusive range.
    pub fn uniform_random(&mut self, min: i32, max: i32) -> i32 {
        if min == max {
            return min;
        }
        let (min, max) = if min > max { (max, min) } else { (min, max) };
        self.uniform_int(min, max)
    }

    /// `uniform_random(max)`: uniform over `0..=max` (swapped to
    /// `max..=0` for a negative `max`, as in the original).
    pub fn uniform_random_up_to(&mut self, max: i32) -> i32 {
        self.uniform_random(0, max)
    }

    /// `std::uniform_int_distribution<unsigned long>(a, b)(rng)` as
    /// instantiated by libstdc++'s `std::shuffle` on 64-bit targets.
    /// For ranges below 2^32 this is the same Lemire downscaling;
    /// wider ranges cannot occur for in-memory slices.
    fn uniform_int_u64(&mut self, a: u64, b: u64) -> u64 {
        let urange = b.wrapping_sub(a);
        debug_assert!(urange < u64::from(u32::MAX));
        a + u64::from(self.lemire((urange + 1) as u32))
    }

    /// `std::uniform_real_distribution<float>(a, b)(rng)`:
    /// `generate_canonical<float, 24>` over mt19937 is a single draw
    /// converted to `float` and divided by 2^32 (clamped below 1 when
    /// the conversion rounds up), then scaled as `u * (b - a) + a`,
    /// all in `float` arithmetic.
    pub fn uniform_real(&mut self, a: f32, b: f32) -> f32 {
        let mut u = self.next_u32() as f32 / 4294967296.0f32;
        if u >= 1.0 {
            u = f32::from_bits(0x3f7f_ffff); // nextafter(1, 0)
        }
        u * (b - a) + a
    }

    /// libstdc++ `std::shuffle`: for ranges small enough relative to
    /// the engine (always, here) it swaps element 1 first when the
    /// length is even, then handles the rest in pairs, drawing one
    /// combined uniform value per pair (`__gen_two_uniform_ints`).
    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        let n = slice.len();
        if n == 0 {
            return;
        }
        // __urngrange / __urange >= __urange, without overflow.
        if u64::from(u32::MAX) / n as u64 >= n as u64 {
            let mut i = 1;
            if n % 2 == 0 {
                let j = self.uniform_int_u64(0, 1) as usize;
                slice.swap(i, j);
                i += 1;
            }
            while i < n {
                let swap_range = i as u64 + 1;
                let x = self.uniform_int_u64(0, swap_range * (swap_range + 1) - 1);
                let first = (x / (swap_range + 1)) as usize;
                let second = (x % (swap_range + 1)) as usize;
                slice.swap(i, first);
                i += 1;
                slice.swap(i, second);
                i += 1;
            }
        } else {
            for i in 1..n {
                let j = self.uniform_int_u64(0, i as u64) as usize;
                slice.swap(i, j);
            }
        }
    }
}

/// The original's default seed, `static_cast<int>(time(nullptr))`
/// converted to the engine's `uint32_t`.
pub fn seed_now() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64 as i32 as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values from the g++ 13.3 / libstdc++ reference program
    // described in the module docs.

    #[test]
    fn raw_sequence_matches_libstdcxx() {
        let cases: [(u32, [u32; 10]); 5] = [
            (
                0,
                [
                    2357136044, 2546248239, 3071714933, 3626093760, 2588848963, 3684848379,
                    2340255427, 3638918503, 1819583497, 2678185683,
                ],
            ),
            (
                1,
                [
                    1791095845, 4282876139, 3093770124, 4005303368, 491263, 550290313, 1298508491,
                    4290846341, 630311759, 1013994432,
                ],
            ),
            (
                42,
                [
                    1608637542, 3421126067, 4083286876, 787846414, 3143890026, 3348747335,
                    2571218620, 2563451924, 670094950, 1914837113,
                ],
            ),
            (
                5489,
                [
                    3499211612, 581869302, 3890346734, 3586334585, 545404204, 4161255391,
                    3922919429, 949333985, 2715962298, 1323567403,
                ],
            ),
            (
                u32::MAX,
                [
                    419326371, 479346978, 3918654476, 2416749639, 3388880820, 2260532800,
                    3350089942, 3309765114, 77050329, 1217888032,
                ],
            ),
        ];
        for (seed, expected) in cases {
            let mut rng = Mt19937::new(seed);
            let got: Vec<u32> = (0..10).map(|_| rng.next_u32()).collect();
            assert_eq!(got, expected, "seed {seed}");
        }
        // Across twist boundaries (draws 620..=630 and 1245..=1255).
        let mut rng = Mt19937::new(42);
        let draws: Vec<u32> = (0..1256).map(|_| rng.next_u32()).collect();
        assert_eq!(
            &draws[620..=630],
            [
                1885367899, 3195638841, 336967606, 1077437785, 108880612, 791707097, 4134543476,
                347346749, 3590507286, 1839596670, 2989186440
            ]
        );
        assert_eq!(
            &draws[1245..=1255],
            [
                3968729143, 2081010389, 1014112781, 2655384025, 3263983643, 1584472022, 2281769037,
                1986571479, 3094592897, 3210363244, 267754137
            ]
        );
    }

    #[test]
    fn uniform_int_matches_libstdcxx() {
        let cases: [((i32, i32), [i32; 8]); 10] = [
            ((0, 1), [1, 1, 0, 0, 0, 0, 0, 1]),
            ((0, 3), [3, 3, 1, 0, 0, 0, 0, 3]),
            ((1, 6), [6, 6, 2, 1, 2, 1, 2, 5]),
            ((-5, 5), [5, 4, -2, -4, -3, -5, -3, 4]),
            ((0, 99), [92, 89, 31, 13, 18, 3, 20, 82]),
            (
                (0, 1_000_000),
                [
                    929617, 890155, 316375, 130707, 183918, 39759, 204560, 826436,
                ],
            ),
            (
                (-1_000_000_000, 1_000_000_000),
                [
                    859232174, -738585412, -632162376, -920481008, -590879442, 652872264,
                    135450053, 64155833,
                ],
            ),
            (
                (i32::MIN, i32::MAX),
                [
                    1845187042,
                    1675701733,
                    -788660963,
                    -1586100095,
                    -1357558364,
                    -1976717911,
                    -1268903938,
                    1402032510,
                ],
            ),
            ((7, 7), [7; 8]),
            (
                (0, i32::MAX),
                [
                    1996335345, 1911592690, 679411342, 280691776, 394962642, 85382868, 439289855,
                    1774758079,
                ],
            ),
        ];
        for ((a, b), expected) in cases {
            let mut rng = Mt19937::new(12345);
            let got: Vec<i32> = (0..8).map(|_| rng.uniform_int(a, b)).collect();
            assert_eq!(got, expected, "range [{a}, {b}]");
        }
    }

    #[test]
    fn uniform_real_matches_libstdcxx() {
        let cases: [((f32, f32), [u32; 8]); 4] = [
            (
                (0.0, 1.0),
                [
                    0x3f4dad76, 0x3e1a9cc5, 0x3f070bb3, 0x3f7ef142, 0x3df3f0b6, 0x3e5bfe84,
                    0x3f23c22a, 0x3db840ed,
                ],
            ),
            (
                (0.3, 0.7),
                [
                    0x3f1f122f, 0x3eb885c1, 0x3f02d17b, 0x3f32c6e7, 0x3eb1fe79, 0x3ec5994e,
                    0x3f0e4daa, 0x3eac067e,
                ],
            ),
            (
                (0.0, 10.0),
                [
                    0x41008c6a, 0x3fc143f6, 0x40a8cea0, 0x411f56c9, 0x3f987672, 0x40097f12,
                    0x40ccb2b4, 0x3f665128,
                ],
            ),
            (
                (-2.5, 2.5),
                [
                    0x3fc231a8, 0xbfdf5e05, 0x3e0cea00, 0x401ead92, 0xbff3c4c7, 0xbfb680ee,
                    0x3f32cad0, 0xc00335db,
                ],
            ),
        ];
        for ((a, b), expected) in cases {
            let mut rng = Mt19937::new(999);
            let got: Vec<u32> = (0..8).map(|_| rng.uniform_real(a, b).to_bits()).collect();
            assert_eq!(got, expected, "range [{a}, {b})");
        }
    }

    #[test]
    fn uniform_random_matches_common_cpp() {
        // Same g++ reference, exercising common.cpp's wrapper: the
        // equal-bounds call between the sequences must not consume a
        // draw, and reversed bounds swap.
        let mut rng = Mt19937::new(42);
        let got: Vec<i32> = (0..8).map(|_| rng.uniform_random(0, 3)).collect();
        assert_eq!(got, [1, 3, 3, 0, 2, 3, 2, 2]);
        let got: Vec<i32> = (0..8).map(|_| rng.uniform_random(100, 200)).collect();
        assert_eq!(got, [115, 145, 115, 110, 105, 146, 187, 133]);
        assert_eq!(rng.uniform_random(5, 5), 5);
        assert_eq!(rng.uniform_random(10, -10), 2);
        assert_eq!(rng.uniform_random(i32::MIN, i32::MAX), -1_533_875_353);
        let mut rng = Mt19937::new(0);
        let got: Vec<i32> = (0..4).map(|_| rng.uniform_random_up_to(9)).collect();
        assert_eq!(got, [5, 5, 7, 8]);
    }

    #[test]
    fn shuffle_matches_libstdcxx() {
        let cases: [(usize, u32, &[i32]); 24] = [
            (1, 1, &[0]),
            (1, 42, &[0]),
            (1, 777, &[0]),
            (2, 1, &[1, 0]),
            (2, 42, &[1, 0]),
            (2, 777, &[1, 0]),
            (3, 1, &[1, 0, 2]),
            (3, 42, &[1, 0, 2]),
            (3, 777, &[2, 0, 1]),
            (4, 1, &[1, 0, 2, 3]),
            (4, 42, &[1, 3, 2, 0]),
            (4, 777, &[1, 2, 0, 3]),
            (5, 1, &[1, 0, 2, 3, 4]),
            (5, 42, &[4, 0, 2, 3, 1]),
            (5, 777, &[2, 0, 4, 1, 3]),
            (6, 1, &[1, 0, 2, 5, 3, 4]),
            (6, 42, &[1, 3, 2, 0, 5, 4]),
            (6, 777, &[1, 4, 0, 5, 2, 3]),
            (7, 1, &[1, 0, 6, 3, 5, 4, 2]),
            (7, 42, &[4, 0, 2, 3, 6, 5, 1]),
            (7, 777, &[2, 5, 4, 1, 3, 6, 0]),
            (10, 1, &[9, 0, 2, 5, 7, 4, 6, 3, 1, 8]),
            (10, 42, &[1, 6, 7, 0, 5, 9, 8, 2, 3, 4]),
            (10, 777, &[8, 6, 0, 7, 2, 9, 4, 5, 1, 3]),
        ];
        for (n, seed, expected) in cases {
            let mut values: Vec<i32> = (0..n as i32).collect();
            Mt19937::new(seed).shuffle(&mut values);
            assert_eq!(values, expected, "n={n} seed={seed}");
        }
    }
}
