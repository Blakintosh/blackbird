//! Plain-language text shared by the Workshop modules: counts with thousands separators, "a, b, and c".

/// `{n:N0}`: `1,234`.
#[must_use]
pub fn n0(n: usize) -> String {
    bb_core::log::group(n)
}

/// `""` for one, `"s"` otherwise.
#[must_use]
pub fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// "a", "a and b", "a, b, and c" (C# `JoinWithAnd`).
#[must_use]
pub fn join_with_and(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [a, b] => format!("{a} and {b}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_lists() {
        assert_eq!(n0(0), "0");
        assert_eq!(n0(999), "999");
        assert_eq!(n0(1000), "1,000");
        assert_eq!(n0(12_345_678), "12,345,678");
        assert_eq!(join_with_and(&["title"]), "title");
        assert_eq!(join_with_and(&["title", "tags"]), "title and tags");
        assert_eq!(join_with_and(&["title", "tags", "gallery"]), "title, tags, and gallery");
    }
}
