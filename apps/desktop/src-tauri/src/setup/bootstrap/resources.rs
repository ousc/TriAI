//! Match the authenticated resource manifest to fixed package paths. Never
//! pass a manifest-supplied filename to the platform file opener.
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    path: String,
    kind: String,
    source: String,
    version: String,
    sha256: String,
    license: String,
    license_sha256: String,
    redistribute: bool,
}

type Reply<T> = Result<T, &'static str>;
const DENY: &str = "FORBIDDEN";

pub(super) fn verify_inventory(
    raw: &[u8],
    distribution: bool,
    mut verify: impl FnMut(&str, &str, bool) -> Reply<()>,
) -> Reply<()> {
    let rows: Vec<Asset> = serde_json::from_slice(raw).map_err(|_| DENY)?;
    let mut paths = BTreeSet::new();
    if rows.iter().any(|row| {
        row.redistribute != distribution
            || row.version.trim().is_empty()
            || row.source.trim().is_empty()
            || !paths.insert(row.path.to_ascii_lowercase())
    }) {
        return Err(DENY);
    }
    let syntax = if cfg!(windows) {
        "grammar/triai-syntax.exe"
    } else {
        "grammar/triai-syntax"
    };
    for (path, kind, notice) in [
        (syntax, "grammar", "grammar/THIRD-PARTY-NOTICES.txt"),
        ("components.json", "runtime", "THIRD-PARTY-NOTICES.txt"),
    ] {
        let entry = rows.iter().find(|row| row.path == path).ok_or(DENY)?;
        if entry.kind != kind || entry.license != notice {
            return Err(DENY);
        }
        verify(path, &entry.sha256, kind == "grammar")?;
        verify(notice, &entry.license_sha256, false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_expected_manifest_mode_and_fixed_notice_paths_are_accepted() {
        let syntax = if cfg!(windows) { "grammar/triai-syntax.exe" } else { "grammar/triai-syntax" };
        let asset = |path: &str, kind: &str, license: &str| json!({
            "path": path, "kind": kind, "license": license, "source": "fixture",
            "version": "1", "redistribute": true, "sha256": "a".repeat(64),
            "license_sha256": "b".repeat(64)
        });
        let rows = vec![
            asset(syntax, "grammar", "grammar/THIRD-PARTY-NOTICES.txt"),
            asset("components.json", "runtime", "THIRD-PARTY-NOTICES.txt"),
        ];
        let check = |rows: &[serde_json::Value]| {
            let mut count = 0;
            verify_inventory(&serde_json::to_vec(rows).unwrap(), true, |path, hash, program| {
                count += 1;
                let expected = if path.ends_with(".txt") { "b" } else { "a" };
                if hash != expected.repeat(64) || program != (path == syntax) {
                    return Err(DENY);
                }
                Ok(())
            }).map(|()| count)
        };
        assert_eq!(check(&rows), Ok(4));
        assert!(check(&rows[..1]).is_err());
        for (field, replacement) in [
            ("license", json!("../license.txt")),
            ("license_sha256", json!("c".repeat(64))),
            ("redistribute", json!(false)),
            ("path", json!(syntax)),
        ] {
            let mut modified = rows.clone();
            modified[1][field] = replacement;
            assert!(check(&modified).is_err());
        }
    }
}
