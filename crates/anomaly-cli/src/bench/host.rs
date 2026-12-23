//! Host facts recorded with every benchmark run: the 1-minute load
//! average, the CPU count and total and available memory, read from
//! `/proc`. The parsers take text so they can be tested on fixed input.

use serde_json::{Value, json};

/// The 1-minute load average in the text of `/proc/loadavg`.
pub fn parse_load1(text: &str) -> Option<f64> {
    let v: f64 = text.split_whitespace().next()?.parse().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v)
}

/// A `/proc/meminfo` field (given in kB there) in bytes.
pub fn meminfo_bytes(text: &str, key: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.split(':').next() == Some(key))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kb.checked_mul(1024)
}

/// The 1-minute load average of this host, if `/proc/loadavg` is readable.
pub fn load1() -> Option<f64> {
    parse_load1(&std::fs::read_to_string("/proc/loadavg").ok()?)
}

/// CPUs available to this process.
pub fn cpus() -> usize {
    std::thread::available_parallelism().map_or(0, std::num::NonZero::get)
}

/// Peak resident bytes of this process (`VmHWM`).
pub fn vm_hwm() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kb.checked_mul(1024)
}

/// The host at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Snapshot {
    /// 1-minute load average.
    pub load1: Option<f64>,
    /// CPUs available.
    pub cpus: usize,
    /// `MemTotal`.
    pub mem_total_bytes: Option<u64>,
    /// `MemAvailable`.
    pub mem_available_bytes: Option<u64>,
}

/// Read the host now.
pub fn snapshot() -> Snapshot {
    let mem = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    Snapshot {
        load1: load1(),
        cpus: cpus(),
        mem_total_bytes: meminfo_bytes(&mem, "MemTotal"),
        mem_available_bytes: meminfo_bytes(&mem, "MemAvailable"),
    }
}

/// The record kept with every run: the host at the start, and the load
/// average at the end.
pub fn run_record(start: &Snapshot, load1_end: Option<f64>) -> Value {
    json!({
        "load1_start": start.load1,
        "load1_end": load1_end,
        "cpus": start.cpus,
        "mem_total_bytes": start.mem_total_bytes,
        "mem_available_bytes": start.mem_available_bytes,
    })
}

/// One line describing the machine.
pub fn machine(s: &Snapshot) -> String {
    let gib = s.mem_total_bytes.map_or(0, |b| b >> 30);
    format!("{} CPUs, {gib} GiB RAM", s.cpus)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_text() {
        assert_eq!(parse_load1("0.52 0.40 0.31 1/234 5678\n"), Some(0.52));
        assert_eq!(parse_load1(""), None);
        assert_eq!(parse_load1("x 1 2"), None);
        assert_eq!(parse_load1("-1 0 0"), None);
        assert_eq!(parse_load1("NaN 0 0"), None);
        let mem = "MemTotal:       11534336 kB\nMemFree: 1 kB\nMemAvailable:    2048 kB\n";
        assert_eq!(meminfo_bytes(mem, "MemTotal"), Some(11_534_336 * 1024));
        assert_eq!(meminfo_bytes(mem, "MemAvailable"), Some(2048 * 1024));
        assert_eq!(meminfo_bytes(mem, "Mem"), None);
        assert_eq!(meminfo_bytes("MemTotal: x kB", "MemTotal"), None);
    }

    #[test]
    fn reads_this_host() {
        let s = snapshot();
        assert!(s.cpus > 0);
        assert!(s.mem_total_bytes.unwrap() > 0);
        assert!(s.load1.is_some());
        assert!(vm_hwm().unwrap() > 0);
        assert!(machine(&s).contains("CPUs"));
        let r = run_record(&s, Some(0.5));
        assert_eq!(r["load1_end"], 0.5);
        assert_eq!(r["cpus"], s.cpus);
    }
}
