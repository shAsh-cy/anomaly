//! Peak memory of the JSON reader, measured in a child process so no
//! other test shares the high-water mark (Linux only: it reads `VmHWM`).
#![cfg(target_os = "linux")]

use crate::io::Limits;

fn hwm_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap()
}

/// About `mib` MiB of Elle operations whose reads return long lists,
/// the shape that dominates real histories.
fn realistic(mib: usize) -> String {
    use std::fmt::Write as _;
    let mut s = String::from("[");
    let mut i = 0u64;
    while s.len() < mib << 20 {
        let k = i % 50;
        let read: Vec<String> = (1..=200).map(|v| (v * 50 + k).to_string()).collect();
        let _ = write!(
            s,
            r#"{{"type":"ok","f":"txn","value":[["append",{k},{v}],["r",{k},[{r}]]],"process":{p},"time":{i},"index":{i}}},"#,
            v = i * 50 + k + 100_000,
            r = read.join(","),
            p = i % 8,
        );
        i += 1;
    }
    s.pop();
    s.push(']');
    s
}

#[test]
#[ignore = "run by reader_peak_is_a_small_multiple_of_the_input in a child process"]
fn peak_child() {
    let shape = std::env::var("ANOMALY_MEM_SHAPE").unwrap();
    let input = match shape.as_str() {
        "realistic" => realistic(16),
        // One list of 8 Mi tiny values, under max_bytes but refused by
        // the value budget; it used to be built in full first.
        "padding" => format!("[[{}0]]", "0,".repeat(8 << 20)),
        // Too long for max_list: refused at element 100,001.
        _ => format!("[[{}0]]", "100000,".repeat(2 << 20)),
    };
    let before = hwm_kib();
    let b = super::bounds(&input, &Limits::default()).unwrap();
    let r = super::json::parse_all(&input, b);
    let peak = hwm_kib().saturating_sub(before);
    println!("PEAK {} {} {}", input.len() >> 10, peak, r.is_ok());
}

#[test]
fn reader_peak_is_a_small_multiple_of_the_input() {
    // (shape, accepted, allowed peak as a multiple of the input).
    // Before the fix (a full serde_json::Value first) the realistic
    // shape peaked near 9x and the refused ones near 16x and 4x.
    for (shape, ok, factor) in [
        ("realistic", true, 8),
        ("padding", false, 1),
        ("long", false, 1),
    ] {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "elle::json_memory::peak_child",
                "--nocapture",
            ])
            .env("ANOMALY_MEM_SHAPE", shape)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().find(|l| l.starts_with("PEAK ")).unwrap();
        let f: Vec<&str> = line.split_whitespace().collect();
        let (input, peak): (u64, u64) = (f[1].parse().unwrap(), f[2].parse().unwrap());
        eprintln!("{shape}: input {input} KiB, reader peak above baseline {peak} KiB");
        assert_eq!(f[3], ok.to_string(), "{shape}");
        assert!(
            peak <= factor * input,
            "{shape}: {peak} KiB for {input} KiB"
        );
    }
}
