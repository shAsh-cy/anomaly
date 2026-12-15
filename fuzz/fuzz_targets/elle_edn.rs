//! Arbitrary bytes into the Elle EDN importer with default limits. Must
//! never panic; run with `-rss_limit_mb=1024` so memory stays bounded.
#![no_main]
#![forbid(unsafe_code)]

use anomaly_history::elle::import_edn;
use anomaly_history::io::Limits;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = import_edn(&text, &Limits::default());
});
