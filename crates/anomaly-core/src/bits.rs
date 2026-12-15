//! Decimal `SUM(w)` results decoded into a bit set (ADR 0006).

/// Longest decimal string decoded; longer sums are not used for inference.
const MAX_DIGITS: usize = 20_000;

/// An arbitrary-size unsigned integer as little-endian 64-bit limbs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Bits {
    limbs: Vec<u64>,
}

impl Bits {
    /// Parse a non-negative decimal integer, allowing a `.000` fraction.
    /// Returns `None` for anything else or for overly long input.
    pub(crate) fn parse_decimal(s: &str) -> Option<Bits> {
        let s = s.trim();
        let int = match s.split_once('.') {
            Some((i, frac)) if frac.bytes().all(|b| b == b'0') => i,
            Some(_) => return None,
            None => s,
        };
        let int = int.strip_prefix('+').unwrap_or(int);
        if int.is_empty() || int.len() > MAX_DIGITS || !int.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // Nineteen digits per step: 10^19 fits a limb, and each step is one
        // pass over the limbs, so decoding costs about 1/19 of digit-wise.
        let mut b = Bits::default();
        let head = int.len() % 19;
        let (first, rest) = int.as_bytes().split_at(head);
        let value = |ds: &[u8]| ds.iter().fold(0u64, |v, d| v * 10 + u64::from(d - b'0'));
        if !first.is_empty() {
            b.mul_add(10u64.pow(u32::try_from(head).unwrap_or(0)), value(first));
        }
        for chunk in rest.chunks(19) {
            b.mul_add(10_000_000_000_000_000_000, value(chunk));
        }
        b.trim();
        Some(b)
    }

    // Splitting a u128 into its low limb and carry truncates on purpose.
    #[allow(clippy::cast_possible_truncation)]
    fn mul_add(&mut self, m: u64, a: u64) {
        let mut carry = u128::from(a);
        for l in &mut self.limbs {
            let v = u128::from(*l) * u128::from(m) + carry;
            *l = v as u64;
            carry = v >> 64;
        }
        if carry > 0 {
            self.limbs.push(carry as u64);
        }
    }

    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    /// Set bit `i`.
    pub(crate) fn set(&mut self, i: u32) {
        let (w, b) = ((i / 64) as usize, i % 64);
        if self.limbs.len() <= w {
            self.limbs.resize(w + 1, 0);
        }
        self.limbs[w] |= 1 << b;
    }

    /// Whether bit `i` is set.
    pub(crate) fn get(&self, i: u32) -> bool {
        self.limbs
            .get((i / 64) as usize)
            .is_some_and(|l| l >> (i % 64) & 1 == 1)
    }

    /// Indices of the set bits, ascending.
    pub(crate) fn ones(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for (w, &l) in self.limbs.iter().enumerate() {
            let mut l = l;
            while l != 0 {
                let b = l.trailing_zeros();
                out.push(u32::try_from(w * 64).unwrap_or(u32::MAX).saturating_add(b));
                l &= l - 1;
            }
        }
        out
    }

    /// Number of set bits.
    pub(crate) fn count(&self) -> u64 {
        self.limbs.iter().map(|l| u64::from(l.count_ones())).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::Bits;

    #[test]
    fn decode() {
        let b = Bits::parse_decimal("6").unwrap();
        assert_eq!(b.ones(), vec![1, 2]);
        assert_eq!(b.count(), 2);
        // 2^64 + 1
        let b = Bits::parse_decimal("18446744073709551617").unwrap();
        assert_eq!(b.ones(), vec![0, 64]);
        assert!(b.get(64) && !b.get(63) && !b.get(500));
        assert_eq!(Bits::parse_decimal("0").unwrap().ones(), Vec::<u32>::new());
        assert_eq!(Bits::parse_decimal(" +5.00 ").unwrap().ones(), vec![0, 2]);
        assert!(Bits::parse_decimal("5.5").is_none());
        assert!(Bits::parse_decimal("-1").is_none());
        assert!(Bits::parse_decimal("").is_none());
        assert!(Bits::parse_decimal(&"9".repeat(20_001)).is_none());
        let mut s = Bits::default();
        s.set(130);
        s.set(2);
        assert_eq!(s.ones(), vec![2, 130]);
        // 2^130 + 4 in decimal.
        let big = Bits::parse_decimal("1361129467683753853853498429727072845828").unwrap();
        assert_eq!(big, s);
    }

    /// Powers of two, written in decimal by repeated doubling, decode to a
    /// single bit at every length modulo the 19-digit step.
    #[test]
    fn powers_of_two() {
        let mut digits = vec![1u8];
        for k in 0..400u32 {
            let text: String = digits.iter().rev().map(|d| char::from(b'0' + d)).collect();
            assert_eq!(
                Bits::parse_decimal(&text).unwrap().ones(),
                vec![k],
                "{text}"
            );
            let mut carry = 0;
            for d in &mut digits {
                let v = *d * 2 + carry;
                *d = v % 10;
                carry = v / 10;
            }
            if carry > 0 {
                digits.push(carry);
            }
        }
    }
}
