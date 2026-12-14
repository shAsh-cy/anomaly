//! JSON nesting depth pre-scan.
//!
//! `serde_json` has its own recursion limit of 128; this scan enforces the
//! (normally smaller) configured `max_depth` before any parsing happens.

/// Whether the JSON text nests `[` and `{` deeper than `max`. Brackets
/// inside strings (including escaped quotes) are ignored. The scan does not
/// validate the JSON; it only bounds the depth the parser will see.
pub(crate) fn depth_exceeds(bytes: &[u8], max: usize) -> bool {
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for &b in bytes {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' | b'{' => {
                depth = depth.saturating_add(1);
                if depth > max {
                    return true;
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::depth_exceeds;

    #[test]
    fn counts_brackets_outside_strings() {
        assert!(!depth_exceeds(b"{}", 1));
        assert!(depth_exceeds(b"{[]}", 1));
        assert!(!depth_exceeds(b"{[]}{[]}", 2));
        assert!(!depth_exceeds(br#"{"a":"[[[[\"[[["}"#, 1));
        assert!(depth_exceeds(br#"{"a":"\\",[[]]}"#, 2));
        assert!(!depth_exceeds(b"]]]{", 1));
        assert!(depth_exceeds(b"[", 0));
    }
}
