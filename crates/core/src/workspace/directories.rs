//! Case-sensitive repository-relative directory grants. Never interpreted as
//! host paths, git pathspecs, regular expressions, or shell patterns.
pub fn valid(dirs: &[String]) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    dirs.iter().all(|path| {
        seen.insert(path)
            && !path.contains(['\\', ':'])
            && !path.chars().any(|c| {
                c.is_control()
                    || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' |
                '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
            })
            && path.split('/').all(|p| {
                !matches!(p, "" | "." | "..") && p.trim() == p && !p.eq_ignore_ascii_case(".git")
            })
    })
}
pub fn includes(dirs: &[String], path: &[u8]) -> bool {
    dirs.is_empty()
        || dirs.iter().any(|dir| {
            path.strip_prefix(dir.as_bytes())
                .is_some_and(|rest| rest.starts_with(b"/"))
        })
}
pub fn descend(dirs: &[String], path: &[u8]) -> bool {
    includes(dirs, path)
        || dirs.iter().any(|d| {
            d.as_bytes()
                .strip_prefix(path)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"))
        })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_directory_boundaries_and_nested_ancestors() {
        let d = ["llvm".into(), "lldb/source".into()];
        assert!(valid(&d));
        assert!(includes(&d, b"llvm/include/test.h"));
        assert!(descend(&d, b"lldb"));
        assert!(includes(&d, b"lldb/source/parser.cpp"));
        for p in [
            "llvm",
            "llvm-old/a",
            "llvm2/a",
            "lldb/test/x",
            "LLDB/source/x",
        ] {
            assert!(!includes(&d, p.as_bytes()));
            assert!(includes(&[], p.as_bytes()));
        }
        assert!(!descend(&d, b"lldb-old"));
        for s in [
            "", "/etc", "a/..", ".", "a//b", "a/", "a/.GIT", "c:/x", "a\\b", "a/ b",
        ] {
            assert!(!valid(&[s.into()]));
        }
    }
}
