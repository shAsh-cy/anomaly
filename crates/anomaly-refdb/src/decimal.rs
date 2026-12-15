//! `SUM(w)` over weights `2^wbit` (ADR 0013).

/// Decimal string of the sum of `2^b` for every `b` in `bits` (repeats
/// add up, as two physical rows with the same weight would).
///
/// Weights are `BIGINT` (`b` at most 62), so each term fits in 63 bits
/// and the sum of fewer than `2^64` terms fits in 128 bits. A term with
/// `b` of 128 or more cannot be stored by a database and is not produced
/// by any generator; it saturates instead of panicking.
pub(crate) fn sum_pow2(bits: impl IntoIterator<Item = u32>) -> String {
    bits.into_iter()
        .map(|b| 1u128.checked_shl(b).unwrap_or(u128::MAX))
        .fold(0u128, u128::saturating_add)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::sum_pow2;

    #[test]
    fn sums() {
        assert_eq!(sum_pow2([]), "0");
        assert_eq!(sum_pow2([0, 1, 3]), "11");
        assert_eq!(sum_pow2([62]), "4611686018427387904");
        assert_eq!(sum_pow2([63, 63]), "18446744073709551616");
        assert_eq!(sum_pow2([62, 61, 0]), "6917529027641081857");
        assert_eq!(sum_pow2([200]), u128::MAX.to_string());
    }
}
