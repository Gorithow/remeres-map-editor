//! Grisu2 shortest-float formatting, as nlohmann::json's
//! `dump()` spelled doubles in the version the original links
//! (3.11.x `detail/conversions/to_chars.hpp`, MIT; algorithm by
//! Florian Loitsch). serde_json/ryu picks the closest shortest
//! decimal, Grisu2 generates the digits of the upper boundary
//! M+ and rounds down toward the value, so for a small fraction
//! of doubles the last digit (or the digit count) differs —
//! scripts comparing `json.encode` output byte for byte, and
//! catalog files rewritten by `dump(2)`, see that difference.
//!
//! This is a faithful port: same diyfp arithmetic (64-bit
//! significands, multiplication rounded ties-up), same
//! boundaries, same cached powers of ten (step 8 from 10^-300),
//! same digit generation and the same fixed/scientific switch
//! (`format_buffer` with min_exp -4, max_exp = digits10 = 15,
//! signed exponent of at least two digits).

/// One `f * 2^e` diyfp.
#[derive(Clone, Copy)]
struct DiyFp {
    f: u64,
    e: i32,
}

impl DiyFp {
    /// Rounded product: only the upper 64 bits of `x.f * y.f`,
    /// ties up. The original emulates this with 32-bit limbs;
    /// a u128 product rounded the same way is bit-identical.
    fn mul(x: DiyFp, y: DiyFp) -> DiyFp {
        let product = u128::from(x.f) * u128::from(y.f);
        DiyFp {
            f: ((product + (1u128 << 63)) >> 64) as u64,
            e: x.e + y.e + 64,
        }
    }

    /// Shift the significand up until its top bit is set.
    fn normalize(self) -> DiyFp {
        debug_assert!(self.f != 0);
        let shift = self.f.leading_zeros();
        DiyFp {
            f: self.f << shift,
            e: self.e - shift as i32,
        }
    }

    /// Re-express with the given (smaller or equal) exponent.
    fn normalize_to(self, target_exponent: i32) -> DiyFp {
        let delta = self.e - target_exponent;
        debug_assert!(delta >= 0);
        DiyFp {
            f: self.f << delta,
            e: target_exponent,
        }
    }
}

/// The value and its rounding boundaries m-/m+, normalized so
/// m- and m+ share an exponent. `value` must be finite and
/// positive. The lower boundary is closer when the significand
/// is exactly the hidden bit (the predecessor is half as far).
fn compute_boundaries(value: f64) -> (DiyFp, DiyFp, DiyFp) {
    const HIDDEN_BIT: u64 = 1 << 52;
    let bits = value.to_bits();
    let exponent = bits >> 52;
    let fraction = bits & (HIDDEN_BIT - 1);
    // Denormal: fraction * 2^-1074. Normal: (2^52 + fraction)
    // * 2^(exponent - 1075).
    let v = if exponent == 0 {
        DiyFp {
            f: fraction,
            e: -1074,
        }
    } else {
        DiyFp {
            f: fraction + HIDDEN_BIT,
            e: exponent as i32 - 1075,
        }
    };
    let lower_boundary_is_closer = fraction == 0 && exponent > 1;
    let m_plus = DiyFp {
        f: 2 * v.f + 1,
        e: v.e - 1,
    };
    let m_minus = if lower_boundary_is_closer {
        DiyFp {
            f: 4 * v.f - 1,
            e: v.e - 2,
        }
    } else {
        DiyFp {
            f: 2 * v.f - 1,
            e: v.e - 1,
        }
    };
    let w_plus = m_plus.normalize();
    let w_minus = m_minus.normalize_to(w_plus.e);
    (v.normalize(), w_minus, w_plus)
}

/// Cached powers `f * 2^e ~= 10^k`, k from -300 in steps of 8,
/// exactly the original's table.
const CACHED_POWERS: [(u64, i32, i32); 79] = [
    (0xAB70FE17C79AC6CA, -1060, -300),
    (0xFF77B1FCBEBCDC4F, -1034, -292),
    (0xBE5691EF416BD60C, -1007, -284),
    (0x8DD01FAD907FFC3C, -980, -276),
    (0xD3515C2831559A83, -954, -268),
    (0x9D71AC8FADA6C9B5, -927, -260),
    (0xEA9C227723EE8BCB, -901, -252),
    (0xAECC49914078536D, -874, -244),
    (0x823C12795DB6CE57, -847, -236),
    (0xC21094364DFB5637, -821, -228),
    (0x9096EA6F3848984F, -794, -220),
    (0xD77485CB25823AC7, -768, -212),
    (0xA086CFCD97BF97F4, -741, -204),
    (0xEF340A98172AACE5, -715, -196),
    (0xB23867FB2A35B28E, -688, -188),
    (0x84C8D4DFD2C63F3B, -661, -180),
    (0xC5DD44271AD3CDBA, -635, -172),
    (0x936B9FCEBB25C996, -608, -164),
    (0xDBAC6C247D62A584, -582, -156),
    (0xA3AB66580D5FDAF6, -555, -148),
    (0xF3E2F893DEC3F126, -529, -140),
    (0xB5B5ADA8AAFF80B8, -502, -132),
    (0x87625F056C7C4A8B, -475, -124),
    (0xC9BCFF6034C13053, -449, -116),
    (0x964E858C91BA2655, -422, -108),
    (0xDFF9772470297EBD, -396, -100),
    (0xA6DFBD9FB8E5B88F, -369, -92),
    (0xF8A95FCF88747D94, -343, -84),
    (0xB94470938FA89BCF, -316, -76),
    (0x8A08F0F8BF0F156B, -289, -68),
    (0xCDB02555653131B6, -263, -60),
    (0x993FE2C6D07B7FAC, -236, -52),
    (0xE45C10C42A2B3B06, -210, -44),
    (0xAA242499697392D3, -183, -36),
    (0xFD87B5F28300CA0E, -157, -28),
    (0xBCE5086492111AEB, -130, -20),
    (0x8CBCCC096F5088CC, -103, -12),
    (0xD1B71758E219652C, -77, -4),
    (0x9C40000000000000, -50, 4),
    (0xE8D4A51000000000, -24, 12),
    (0xAD78EBC5AC620000, 3, 20),
    (0x813F3978F8940984, 30, 28),
    (0xC097CE7BC90715B3, 56, 36),
    (0x8F7E32CE7BEA5C70, 83, 44),
    (0xD5D238A4ABE98068, 109, 52),
    (0x9F4F2726179A2245, 136, 60),
    (0xED63A231D4C4FB27, 162, 68),
    (0xB0DE65388CC8ADA8, 189, 76),
    (0x83C7088E1AAB65DB, 216, 84),
    (0xC45D1DF942711D9A, 242, 92),
    (0x924D692CA61BE758, 269, 100),
    (0xDA01EE641A708DEA, 295, 108),
    (0xA26DA3999AEF774A, 322, 116),
    (0xF209787BB47D6B85, 348, 124),
    (0xB454E4A179DD1877, 375, 132),
    (0x865B86925B9BC5C2, 402, 140),
    (0xC83553C5C8965D3D, 428, 148),
    (0x952AB45CFA97A0B3, 455, 156),
    (0xDE469FBD99A05FE3, 481, 164),
    (0xA59BC234DB398C25, 508, 172),
    (0xF6C69A72A3989F5C, 534, 180),
    (0xB7DCBF5354E9BECE, 561, 188),
    (0x88FCF317F22241E2, 588, 196),
    (0xCC20CE9BD35C78A5, 614, 204),
    (0x98165AF37B2153DF, 641, 212),
    (0xE2A0B5DC971F303A, 667, 220),
    (0xA8D9D1535CE3B396, 694, 228),
    (0xFB9B7CD9A4A7443C, 720, 236),
    (0xBB764C4CA7A44410, 747, 244),
    (0x8BAB8EEFB6409C1A, 774, 252),
    (0xD01FEF10A657842C, 800, 260),
    (0x9B10A4E5E9913129, 827, 268),
    (0xE7109BFBA19C0C9D, 853, 276),
    (0xAC2820D9623BF429, 880, 284),
    (0x80444B5E7AA7CF85, 907, 292),
    (0xBF21E44003ACDD2D, 933, 300),
    (0x8E679C2F5E44FF8F, 960, 308),
    (0xD433179D9C8CB841, 986, 316),
    (0x9E19DB92B4E31BA9, 1013, 324),
];

/// The cached power that scales a normalized diyfp with binary
/// exponent `e` into the digit-generation window
/// alpha = -60 ..= gamma = -32 (the selection formula is the
/// original's integer approximation of
/// `ceil((alpha - e - 1) * log10(2))`).
fn cached_power_for_binary_exponent(e: i32) -> (u64, i32, i32) {
    let f = -60 - e - 1;
    let k = (f * 78913) / (1 << 18) + i32::from(f > 0);
    let index = (300 + k + 7) / 8;
    CACHED_POWERS[index as usize]
}

/// For n != 0: `(k, 10^(k-1))` with `10^(k-1) <= n < 10^k`.
/// For n == 0: `(1, 1)`.
fn find_largest_pow10(n: u32) -> (i32, u32) {
    let mut pow10 = 1u32;
    let mut k = 1;
    while pow10 <= n / 10 {
        pow10 *= 10;
        k += 1;
    }
    (k, pow10)
}

/// Decrement the digit buffer by one last-place unit while
/// that takes the generated number closer to the value without
/// leaving [M-, M+]. All quantities share the diyfp exponent;
/// `rest` is M+ minus the generated number, `dist` is M+ minus
/// the value, `delta` is M+ minus M-.
fn grisu2_round(buffer: &mut [u8], dist: u64, delta: u64, mut rest: u64, ten_k: u64) {
    debug_assert!(!buffer.is_empty());
    // Written to avoid unsigned overflow, as in the original;
    // wrapping mirrors its arithmetic bit for bit.
    while rest < dist
        && delta.wrapping_sub(rest) >= ten_k
        && (rest.wrapping_add(ten_k) < dist
            || dist.wrapping_sub(rest) > rest.wrapping_add(ten_k).wrapping_sub(dist))
    {
        let last = buffer.last_mut().expect("buffer checked non-empty");
        debug_assert!(*last != b'0');
        *last -= 1;
        rest = rest.wrapping_add(ten_k);
    }
}

/// Generate the digits of a decimal in [M-, M+]: digits of M+
/// from the left, stopping as soon as the remainder fits in
/// the interval, then rounding down toward the value. M- and
/// M+ share an exponent in -60..=-32. Returns the digit bytes
/// and the decimal exponent (`value = digits * 10^exponent`,
/// adjusted from the incoming exponent).
fn grisu2_digit_gen(
    m_minus: DiyFp,
    w: DiyFp,
    m_plus: DiyFp,
    mut decimal_exponent: i32,
) -> (Vec<u8>, i32) {
    debug_assert!((-60..=-32).contains(&m_plus.e));
    let mut delta = m_plus.f - m_minus.f;
    let mut dist = m_plus.f - w.f;
    let shift = (-m_plus.e) as u32;
    let one_f = 1u64 << shift;
    // Split M+ into integral part p1 and fractional part p2.
    let mut p1 = (m_plus.f >> shift) as u32;
    let mut p2 = m_plus.f & (one_f - 1);
    debug_assert!(p1 > 0);
    let mut buffer: Vec<u8> = Vec::with_capacity(17);

    // Integral digits, most significant first.
    let (k, mut pow10) = find_largest_pow10(p1);
    let mut n = k;
    while n > 0 {
        let d = p1 / pow10;
        let r = p1 % pow10;
        debug_assert!(d <= 9);
        buffer.push(b'0' + d as u8);
        p1 = r;
        n -= 1;
        let rest = (u64::from(p1) << shift).wrapping_add(p2);
        if rest <= delta {
            decimal_exponent += n;
            let ten_n = u64::from(pow10).wrapping_shl(shift);
            grisu2_round(&mut buffer, dist, delta, rest, ten_n);
            return (buffer, decimal_exponent);
        }
        pow10 /= 10;
    }

    // Fractional digits: repeatedly multiply the remainder
    // by 10 and extract the digit above the binary point.
    debug_assert!(p2 > delta);
    let mut m = 0;
    loop {
        p2 = p2.wrapping_mul(10);
        let d = p2 >> shift;
        let r = p2 & (one_f - 1);
        debug_assert!(d <= 9);
        buffer.push(b'0' + d as u8);
        p2 = r;
        m += 1;
        delta = delta.wrapping_mul(10);
        dist = dist.wrapping_mul(10);
        if p2 <= delta {
            break;
        }
    }
    decimal_exponent -= m;
    grisu2_round(&mut buffer, dist, delta, p2, one_f);
    (buffer, decimal_exponent)
}

/// Shortest Grisu2 digits for a finite positive double:
/// `value = digits * 10^decimal_exponent`.
fn grisu2_digits(value: f64) -> (Vec<u8>, i32) {
    let (v, m_minus, m_plus) = compute_boundaries(value);
    let (cached_f, cached_e, cached_k) = cached_power_for_binary_exponent(m_plus.e);
    let c = DiyFp {
        f: cached_f,
        e: cached_e,
    };
    let w = DiyFp::mul(v, c);
    let w_minus = DiyFp::mul(m_minus, c);
    let w_plus = DiyFp::mul(m_plus, c);
    // The cached power and the multiplications are rounded, so
    // shrink the interval by one ulp on each side; any decimal
    // inside then still rounds back to the value.
    let scaled_minus = DiyFp {
        f: w_minus.f.wrapping_add(1),
        e: w_minus.e,
    };
    let scaled_plus = DiyFp {
        f: w_plus.f.wrapping_sub(1),
        e: w_plus.e,
    };
    grisu2_digit_gen(scaled_minus, w, scaled_plus, -cached_k)
}

/// Spell a double the way nlohmann's `dump()` does: Grisu2
/// digits, fixed notation while the decimal point position
/// stays in -4..=15 (`0.0001` fixed, `1e-05` and `1e+15`
/// scientific), a trailing `.0` on integral floats, signed
/// exponent of at least two digits. NaN and infinities dump
/// as `null`, as in the original serializer.
pub fn format_f64(value: f64) -> String {
    if !value.is_finite() {
        return "null".to_owned();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return format!("{sign}0.0");
    }
    let (digits, decimal_exponent) = grisu2_digits(value.abs());
    let digits = std::str::from_utf8(&digits).expect("digits are ASCII");
    let len = digits.len() as i32;
    // Decimal point position relative to the digit string.
    let n = len + decimal_exponent;
    if len <= n && n <= 15 {
        format!("{sign}{digits}{}.0", "0".repeat((n - len) as usize))
    } else if 0 < n && n <= 15 {
        format!("{sign}{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -4 < n && n <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let mantissa = if len == 1 {
            digits.to_owned()
        } else {
            format!("{}.{}", &digits[..1], &digits[1..])
        };
        let exponent = n - 1;
        format!(
            "{sign}{mantissa}e{}{:02}",
            if exponent < 0 { "-" } else { "+" },
            exponent.abs()
        )
    }
}

/// Rewrite the float tokens of serde_json output (compact or
/// pretty) into nlohmann `dump()` spelling. Integer tokens
/// and string contents pass through untouched; a float token
/// parses back to the exact double serde_json spelled, which
/// is then respelled by Grisu2.
pub fn rewrite_json_floats(encoded: &str) -> String {
    let bytes = encoded.as_bytes();
    let mut out = String::with_capacity(encoded.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                let start = index;
                index += 1;
                while index < bytes.len() {
                    match bytes[index] {
                        b'\\' => index += 2,
                        b'"' => {
                            index += 1;
                            break;
                        }
                        _ => index += 1,
                    }
                }
                out.push_str(&encoded[start..index.min(encoded.len())]);
            }
            b'-' | b'0'..=b'9' => {
                let start = index;
                while index < bytes.len()
                    && matches!(bytes[index], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                {
                    index += 1;
                }
                let token = &encoded[start..index];
                if token.contains(['.', 'e', 'E']) {
                    match token.parse::<f64>() {
                        Ok(value) => out.push_str(&format_f64(value)),
                        Err(_) => out.push_str(token),
                    }
                } else {
                    out.push_str(token);
                }
            }
            _ => {
                out.push(bytes[index] as char);
                index += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{format_f64, rewrite_json_floats};

    #[test]
    fn nlohmann_spelling() {
        for (value, expected) in [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (0.1, "0.1"),
            (1.0 / 3.0, "0.3333333333333333"),
            (2.5, "2.5"),
            (1e-7, "1e-07"),
            (1e19, "1e+19"),
            (0.00001, "1e-05"),
            (0.0001, "0.0001"),
            (1e15, "1e+15"),
            (1000000000000000.5, "1.0000000000000005e+15"),
            (123456789012345.5, "123456789012345.5"),
            (9223372036854775808.0, "9.223372036854776e+18"),
            (f64::MAX, "1.7976931348623157e+308"),
            (f64::MIN_POSITIVE, "2.2250738585072014e-308"),
            (f64::from_bits(1), "5e-324"),
            (f64::from_bits(2), "1e-323"),
            (f64::NAN, "null"),
            (f64::INFINITY, "null"),
            (f64::NEG_INFINITY, "null"),
            // Where Grisu2 and ryu (serde_json) disagree: ryu
            // spells these 1.6269830806113058e+15,
            // -476.4663769236316, 2.80827964618071e-115 and
            // 8.45806646762353e+74.
            (1626983080611305.8, "1.6269830806113057e+15"),
            (-476.4663769236316, "-476.46637692363163"),
            (2.80827964618071e-115, "2.8082796461807102e-115"),
            (8.45806646762353e74, "8.458066467623529e+74"),
        ] {
            assert_eq!(format_f64(value), expected, "value {value:?}");
        }
    }

    #[test]
    fn roundtrips_random_bit_patterns() {
        // Deterministic xorshift64 over raw bit patterns: the
        // spelling must parse back to the identical double and
        // never need more than 17 significant digits.
        let mut state = 0x9E3779B97F4A7C15u64;
        let mut checked = 0;
        for _ in 0..100_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let value = f64::from_bits(state);
            if !value.is_finite() || value == 0.0 {
                continue;
            }
            let spelled = format_f64(value);
            let parsed: f64 = spelled.parse().expect("spelling parses");
            assert_eq!(parsed.to_bits(), value.to_bits(), "{value:?} -> {spelled}");
            let mantissa = spelled.split(['e', 'E']).next().unwrap_or(&spelled);
            let digits = mantissa
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>();
            let significant = digits.trim_start_matches('0').trim_end_matches('0');
            assert!(
                significant.len() <= 17,
                "{value:?} -> {spelled} has {} significant digits",
                significant.len()
            );
            checked += 1;
        }
        assert!(checked > 90_000, "checked {checked}");
    }

    #[test]
    fn rewrites_only_float_tokens() {
        assert_eq!(
            rewrite_json_floats(r#"{"a":1,"b":1e19,"c":"1e-7","d":-0.0,"e":2.5}"#),
            r#"{"a":1,"b":1e+19,"c":"1e-7","d":-0.0,"e":2.5}"#
        );
        assert_eq!(
            rewrite_json_floats("[\n  1626983080611305.8,\n  -9223372036854775808\n]"),
            "[\n  1.6269830806113057e+15,\n  -9223372036854775808\n]"
        );
    }
}
