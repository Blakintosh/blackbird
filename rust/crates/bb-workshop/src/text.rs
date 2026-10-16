//! Plain-language text shared by the Workshop modules: counts with thousands separators, "a, b, and c", and one
//! sentence for an IO failure (the IO half of C# `ErrorText.Describe`).

use std::io;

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

const SHARING_VIOLATION: i32 = 32;
const LOCK_VIOLATION: i32 = 33;
const HANDLE_DISK_FULL: i32 = 39;
const DISK_FULL: i32 = 112;
const PATH_NOT_FOUND: i32 = 3;
const FILENAME_EXCED_RANGE: i32 = 206;

/// One plain sentence for an IO failure, as C# `ErrorText.Describe` words it.
#[must_use]
pub fn describe_io(error: &io::Error) -> String {
    match (error.kind(), error.raw_os_error()) {
        (_, Some(SHARING_VIOLATION | LOCK_VIOLATION)) => "A file is open in another program. Close it and try again.",
        (_, Some(DISK_FULL | HANDLE_DISK_FULL)) => "The disk is full.",
        (_, Some(PATH_NOT_FOUND)) => "A folder it needed isn't there any more.",
        (_, Some(FILENAME_EXCED_RANGE)) => "A path is too long for Windows.",
        (io::ErrorKind::PermissionDenied, _) => {
            "Windows denied access. Close anything using these files, or check the folder's permissions."
        }
        (io::ErrorKind::NotFound, _) => "A file it needed isn't there any more.",
        _ => "Windows couldn't read or write a file.",
    }
    .to_owned()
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
