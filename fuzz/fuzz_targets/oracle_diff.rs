//! Oracle differential on the syntactic space: the bytes choose a small
//! history (`anomaly_oracle_brute::syntax::from_bytes`: up to 4
//! transactions of up to 3 micro-operations on up to 3 rows in two
//! groups, every outcome and order), the checker runs at every model, and
//! for every model it rules out the brute-force oracle must not find a
//! consistent completion (R2): a failure here is a P0 soundness bug. The
//! same property runs as a seeded test in
//! `crates/anomaly-oracle-brute/tests/oracle_diff.rs`.
#![no_main]
#![forbid(unsafe_code)]

use anomaly_fuzz::oracle;
use anomaly_oracle_brute::syntax::from_bytes;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let h = from_bytes(data);
    if let Some(model) = oracle::compare(&h).violation {
        panic!(
            "soundness violation: checker says inconsistent with {model}, oracle finds a consistent completion\n{}",
            anomaly_history::io::write_history(&h)
        );
    }
});
