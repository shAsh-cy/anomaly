//! `SUM(w)` over weights `2^wbit` as an exact decimal string.

/// Decimal string of the sum of `2^b` for every `b` in `bits` (repeats
/// add up, as two physical rows with the same weight would).
pub(crate) fn sum_pow2(bits: impl IntoIterator<Item = u32>) -> String {
    let mut limbs: Vec<u64> = Vec::new();
    for b in bits {
        let i = (b / 64) as usize;
        if limbs.len() <= i {
            limbs.resize(i + 1, 0);
        }
        let mut carry = 1u64 << (b % 64);
        let mut j = i;
        while carry != 0 {
            if j == limbs.len() {
                limbs.push(0);
            }
            let (v, o) = limbs[j].overflowing_add(carry);
            limbs[j] = v;
            carry = u64::from(o);
            j += 1;
        }
    }
    to_decimal(limbs)
}

/// Decimal digits of a little-endian base-2^64 number.
fn to_decimal(mut limbs: Vec<u64>) -> String {
    const CHUNK: u64 = 10_000_000_000_000_000_000;
    let mut parts: Vec<u64> = Vec::new();
    while limbs.iter().any(|l| *l != 0) {
        let mut rem: u128 = 0;
        for l in limbs.iter_mut().rev() {
            let cur = (rem << 64) | u128::from(*l);
            // The quotient fits in 64 bits because rem < CHUNK.
            *l = u64::try_from(cur / u128::from(CHUNK)).unwrap_or(u64::MAX);
            rem = cur % u128::from(CHUNK);
        }
        parts.push(u64::try_from(rem).unwrap_or(0));
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
    }
    let Some(top) = parts.pop() else {
        return "0".into();
    };
    let mut s = top.to_string();
    for p in parts.iter().rev() {
        let digits = p.to_string();
        s.extend(std::iter::repeat_n('0', 19 - digits.len()));
        s.push_str(&digits);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::sum_pow2;

    #[test]
    fn sums() {
        assert_eq!(sum_pow2([]), "0");
        assert_eq!(sum_pow2([0, 1, 3]), "11");
        assert_eq!(sum_pow2([63, 63]), "18446744073709551616");
        assert_eq!(sum_pow2([64]), "18446744073709551616");
        assert_eq!(sum_pow2([128]), "340282366920938463463374607431768211456");
        assert_eq!(
            sum_pow2([200, 0]),
            "1606938044258990275541962092341162602522202993782792835301377"
        );
    }
}
