//! A bounded structured history decoded from the bytes (see
//! `anomaly_fuzz::generate`) runs through `anomaly_core::check` with a
//! step budget; the checker must never panic. For every model it rules
//! out, the brute-force oracle must not find a consistent completion
//! (R2): a failure here is a P0 soundness bug.
#![no_main]
#![forbid(unsafe_code)]

use anomaly_fuzz::{generate, oracle};
use arbitrary::Unstructured;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(h) = generate::history(&mut Unstructured::new(data)) else {
        return;
    };
    if let Some(model) = oracle::compare(&h).violation {
        panic!(
            "soundness violation: checker says inconsistent with {model}, oracle finds a consistent completion\n{}",
            anomaly_history::io::write_history(&h)
        );
    }
});
