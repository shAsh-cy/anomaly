//! The string entry points of `anomaly-wasm`, called natively. The bytes
//! are split at the first NUL into an options string and an input; the
//! input goes to `check_str`, and the report (or the raw input) to
//! `narrate_str`. Every call must return a string, never panic.
#![no_main]
#![forbid(unsafe_code)]

use anomaly_wasm::{check_str, narrate_str};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let (options, input) = match text.split_once('\0') {
        Some((o, i)) => (o, i),
        None => ("", text.as_ref()),
    };
    let out = check_str(input, options);
    for id in 0..4 {
        let _ = narrate_str(&out, id);
    }
    let _ = narrate_str(input, 0);
});
