//! Quoting for POSIX shell scripts.

/// Quotes one word so a POSIX shell reads it back unchanged.
///
/// Words made only of safe characters stay as they are; everything else is
/// wrapped in single quotes, with embedded single quotes written as `'\''`.
pub fn quote(word: &str) -> String {
    let safe = !word.is_empty()
        && word.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '_' | '-' | '.' | '/' | ':' | '=' | '+' | ',' | '@' | '%')
        });
    if safe {
        return word.to_string();
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// Quotes and joins a command line.
pub fn join<S: AsRef<str>>(words: &[S]) -> String {
    words
        .iter()
        .map(|word| quote(word.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_words_are_left_alone() {
        assert_eq!(quote("proot-distro"), "proot-distro");
        assert_eq!(quote("/usr/bin/wine64"), "/usr/bin/wine64");
        assert_eq!(quote("DISPLAY=:0"), "DISPLAY=:0");
    }

    #[test]
    fn unsafe_words_are_single_quoted() {
        assert_eq!(quote(""), "''");
        assert_eq!(quote("my file.exe"), "'my file.exe'");
        assert_eq!(quote("it's"), "'it'\\''s'");
        assert_eq!(quote("$(rm -rf ~)"), "'$(rm -rf ~)'");
        assert_eq!(quote("a;b"), "'a;b'");
        assert_eq!(join(&["echo", "a b", "c"]), "echo 'a b' c");
    }
}
