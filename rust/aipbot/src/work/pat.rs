//! Hand-written equivalents of the regular expressions of the ported files (std has no regex). Each function names the JS pattern it
//! replaces; the parity fixtures run every pattern of the work layer over every block and item name of 1.21.1 plus edge strings
//! (scripts/bot/work_fixtures.js `patterns`), so a difference in any of them fails `tests/work_l3.rs`.

/// `.` of a JS regex matches anything but a line terminator.
pub fn no_lt(s: &str) -> bool {
    !s.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
}

/// `^(?:minecraft:)?` stripped once (`replace(/^minecraft:/, '')`).
pub fn bare(n: &str) -> &str {
    n.strip_prefix("minecraft:").unwrap_or(n)
}

/// `/^(minecraft:)?(air|cave_air|void_air)$/`.
pub fn is_air_ns(n: &str) -> bool {
    matches!(bare(n), "air" | "cave_air" | "void_air")
}

/// `/(^|:)(a|b|...)$/`: the name, or the part after its LAST colon that the pattern can reach, is one of `set`.
/// (The alternation is anchored at the end; `(^|:)` starts at the beginning or right after any colon.)
pub fn tail_is(n: &str, set: &[&str]) -> bool {
    if set.contains(&n) {
        return true;
    }
    // every suffix that follows a ':' in the string
    n.char_indices()
        .filter(|(_, c)| *c == ':')
        .any(|(i, _)| set.contains(&&n[i + 1..]))
}

/// `/X$/` where X is a literal: ends with it.
pub fn ends(n: &str, suffix: &str) -> bool {
    n.ends_with(suffix)
}

/// `/^.*S$/` (`.*_fence` style, anchored both ends): ends with `s` and the part before it has no line terminator.
pub fn dot_suffix(n: &str, s: &str) -> bool {
    n.ends_with(s) && no_lt(&n[..n.len() - s.len()])
}

/// `/^P.*$/`: starts with `p` and the rest has no line terminator.
pub fn dot_prefix(n: &str, p: &str) -> bool {
    n.starts_with(p) && no_lt(&n[p.len()..])
}

/// `[a-z_]+` / `[a-z_]*`: every char a lower-case ASCII letter or `_` (`plus`: at least one).
pub fn az_(s: &str, plus: bool) -> bool {
    (!plus || !s.is_empty()) && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// `[a-z]+`.
pub fn az(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase())
}

/// `(?:[a-z]+_)?shulker_box` anchored at both ends of `s`.
pub fn shulker(s: &str) -> bool {
    s == "shulker_box" || s.strip_suffix("_shulker_box").is_some_and(az)
}

/// `/^(e1|e2|...|.*s1|.*s2|...|p1.*|...)$/`: one of the exact names, a `.*`-suffix or a `.*`-prefix alternative.
pub fn alt(n: &str, exact: &[&str], dot_suffixes: &[&str], dot_prefixes: &[&str]) -> bool {
    exact.contains(&n)
        || dot_suffixes.iter().any(|s| dot_suffix(n, s))
        || dot_prefixes.iter().any(|p| dot_prefix(n, p))
}
