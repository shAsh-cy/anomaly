//! Arbitrary bytes into the JSONL history reader with default limits.
//! Must never panic. A history that parses must survive a write and read
//! round trip unchanged.
#![no_main]
#![forbid(unsafe_code)]

use anomaly_history::io::{Limits, read_history, read_history_from, write_history};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = Limits::default();
    let from_bytes = read_history_from(data, &limits);
    if let Ok(text) = std::str::from_utf8(data) {
        let from_str = read_history(text, &limits);
        assert_eq!(from_str, from_bytes, "str and byte readers disagree");
    }
    if let Ok(h) = from_bytes {
        let again = read_history(&write_history(&h), &limits);
        assert_eq!(
            again.as_ref(),
            Ok(&h),
            "write and read round trip changed the history"
        );
    }
});
