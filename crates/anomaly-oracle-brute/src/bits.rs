//! Aggregate results. `SUM(w)` is the sum of `2^wbit` over the matched
//! rows, computed with carries in arbitrary precision: the oracle does not
//! assume the weights of a group are distinct or that the sum fits 64 bits
//! (format 2, ADR 0013, makes a correct sum below 2^63 only when they
//! are). The group restriction needs no code here: an aggregate's
//! predicate carries `grp = g`, and a row matches only if its `grp`, fixed
//! by the create at the head of its chain, is g. The recorded decimal
//! string is converted to binary digits and compared.

/// Longest decimal string the oracle converts. Longer results are treated
/// as unexplainable (no generator produces them; this bounds the work).
const MAX_DIGITS: usize = 4096;

/// The recorded result of an aggregate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Expected {
    /// Result unknown: any version set fits.
    Unknown,
    /// Not a decimal number the oracle accepts: no version set fits.
    Invalid,
    /// `COUNT(*)`.
    Count(u64),
    /// `SUM(w)`, as binary digits, least significant first, no trailing zeros.
    Sum(Vec<bool>),
}

/// Parse a recorded aggregate value.
pub(crate) fn parse_expected(count: bool, s: &str) -> Expected {
    if s.is_empty() || s.len() > MAX_DIGITS || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Expected::Invalid;
    }
    if count {
        return s.parse::<u64>().map_or(Expected::Invalid, Expected::Count);
    }
    Expected::Sum(decimal_to_bits(s))
}

/// Convert decimal digits to binary digits by repeated halving.
fn decimal_to_bits(s: &str) -> Vec<bool> {
    let mut digits: Vec<u8> = s.bytes().map(|b| b - b'0').collect();
    let mut bits = Vec::new();
    while digits.iter().any(|&d| d != 0) {
        let mut rem = 0u8;
        for d in &mut digits {
            let cur = rem * 10 + *d;
            *d = cur / 2;
            rem = cur % 2;
        }
        bits.push(rem == 1);
    }
    bits
}

impl Expected {
    /// Whether the matched rows (given by their weight exponents) produce
    /// this result.
    pub fn fits(&self, matched_wbits: &[u32]) -> bool {
        match self {
            Expected::Unknown => true,
            Expected::Invalid => false,
            Expected::Count(n) => u64::try_from(matched_wbits.len()).is_ok_and(|m| m == *n),
            Expected::Sum(bits) => sum_bits(matched_wbits, bits.len()).is_some_and(|s| s == *bits),
        }
    }
}

/// Binary digits of `sum(2^b)`, or `None` if the sum needs more than
/// `limit` digits (then it cannot equal a value of `limit` digits).
fn sum_bits(wbits: &[u32], limit: usize) -> Option<Vec<bool>> {
    let mut acc = vec![false; limit + 1];
    for &b in wbits {
        let mut i = usize::try_from(b).ok()?;
        if i >= limit {
            return None;
        }
        // Add 2^i with carry.
        while acc.get(i).copied()? {
            acc[i] = false;
            i += 1;
        }
        *acc.get_mut(i)? = true;
    }
    while acc.last() == Some(&false) {
        acc.pop();
    }
    if acc.len() > limit {
        return None;
    }
    Some(acc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_round_trip() {
        assert_eq!(decimal_to_bits("0"), Vec::<bool>::new());
        assert_eq!(decimal_to_bits("6"), vec![false, true, true]);
        let big = "340282366920938463463374607431768211456"; // 2^128
        let b = decimal_to_bits(big);
        assert_eq!(b.len(), 129);
        assert!(b[128] && b[..128].iter().all(|x| !x));
    }

    #[test]
    fn fits_sum_count_and_invalid() {
        assert!(parse_expected(false, "6").fits(&[1, 2]));
        assert!(!parse_expected(false, "6").fits(&[1]));
        assert!(!parse_expected(false, "6").fits(&[1, 2, 3]));
        assert!(parse_expected(false, "0").fits(&[]));
        assert!(!parse_expected(false, "0").fits(&[0]));
        // Equal exponents carry: 2^1 + 2^1 = 4.
        assert!(parse_expected(false, "4").fits(&[1, 1]));
        assert!(parse_expected(true, "2").fits(&[7, 9]));
        assert!(!parse_expected(true, "2").fits(&[7]));
        assert_eq!(parse_expected(true, "x1"), Expected::Invalid);
        assert_eq!(parse_expected(false, ""), Expected::Invalid);
        assert_eq!(
            parse_expected(true, "99999999999999999999999"),
            Expected::Invalid
        );
        assert!(!Expected::Invalid.fits(&[]));
        assert!(Expected::Unknown.fits(&[4]));
        assert!(!parse_expected(false, "1").fits(&[u32::MAX]));
        // Two rows of one group at wbit 62 carry past 2^63.
        assert!(parse_expected(false, "9223372036854775808").fits(&[62, 62]));
        assert!(!parse_expected(false, "+4").fits(&[2]));
        assert_eq!(
            parse_expected(false, &"9".repeat(MAX_DIGITS + 1)),
            Expected::Invalid
        );
    }
}
