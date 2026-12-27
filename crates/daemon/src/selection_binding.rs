//! A local consistency check for a private, published desktop store.
//! No paths are copied into the store. Authorization and integrity of the
//! directory are checked by the caller. This digest is not a signature.
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const MAX_POLICY: usize = 16 * 1024 * 1024;
const ERROR: &str = "BAD_PROFILE";

// The Windows launcher deliberately inherits no diagnostic stream. Keep
// branch movement distinct from a crash, without forwarding private text.
#[cfg(windows)]
pub const SELECTION_CHANGED: u32 = 0x5452_0001;
#[cfg(windows)]
pub const SELECTION_DENIED: u32 = 0x5452_0002;

/// Both ends pass a strictly decoded desktop record. Encode fields in
/// wire-independent order (serde_json feature unification can change map order).
pub fn digest(
    profile: &Value,
    workspace: &str,
    release: &str,
    grammar_sha256: &str,
    policy: &[u8],
) -> Result<String, &'static str> {
    digest_for(profile, workspace, release, grammar_sha256, policy, false)
}

/// Keep existing syntax-only publications byte-compatible. Only an explicit
/// host selection binds the second repository to the bare module "api".
pub fn digest_for(
    profile: &Value,
    workspace: &str,
    release: &str,
    grammar_sha256: &str,
    policy: &[u8],
    api_slot: bool,
) -> Result<String, &'static str> {
    let repositories = profile["repositories"].as_array().ok_or(ERROR)?;
    if profile.as_object().is_none_or(|obj| obj.len() != 2)
        || profile["schema"] != "triai-selection/1"
        || !(1..=2).contains(&repositories.len())
        || (api_slot && repositories.len() != 2)
        || workspace.trim().is_empty() || release.trim().is_empty()
        || grammar_sha256.len() != 64
        || !grammar_sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || policy.is_empty() || policy.len() > MAX_POLICY
    {
        return Err(ERROR);
    }
    let mut hash = Sha256::new();
    let prefix: &[u8] = if api_slot {
        b"triai/selection-binding/api-slot/1\0"
    } else {
        b"triai/selection-binding/1\0"
    };
    hash.update(prefix);
    hash.update([repositories.len() as u8]);
    let mut append = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
    };
    for field in [workspace, release, grammar_sha256] {
        append(field.as_bytes());
    }
    const KEYS: [&str; 6] = ["path", "device", "inode", "name", "branch", "commit"];
    for row in repositories {
        let fields = row.as_object().ok_or(ERROR)?;
        if fields.len() != KEYS.len() { return Err(ERROR); }
        for key in KEYS {
            let value = fields.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or(ERROR)?;
            append(value.as_bytes());
        }
    }
    append(policy);
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_explicit_slot_changes_the_binding_prefix() {
        let row = |name: &str, inode: &str| json!({
            "path":format!("/work/{name}"), "device":"1","inode":inode,
            "name":name,"branch":"main","commit":"a".repeat(40)
        });
        let mut profile = json!({"schema":"triai-selection/1","repositories":[row("app","3"),row("api","4")]});
        let grammar = "b".repeat(64);
        let commit = "a".repeat(40);
        let expected = |prefix: &[u8]| {
            let mut bytes = prefix.to_vec();
            bytes.push(2);
            for item in [
                "w","a",grammar.as_str(),"/work/app","1","3","app","main",commit.as_str(),
                "/work/api","1","4","api","main",commit.as_str(),"{}",
            ] {
                bytes.extend_from_slice(&(item.len() as u64).to_be_bytes());
                bytes.extend_from_slice(item.as_bytes());
            }
            format!("{:x}", Sha256::digest(bytes))
        };
        let legacy = digest(&profile, "w", "a", &grammar, b"{}").unwrap();
        let slot = digest_for(&profile, "w", "a", &grammar, b"{}", true).unwrap();
        assert_eq!(legacy, expected(b"triai/selection-binding/1\0"));
        assert_eq!(legacy, digest_for(&profile, "w", "a", &grammar, b"{}", false).unwrap());
        assert_eq!(slot, expected(b"triai/selection-binding/api-slot/1\0"));
        assert_ne!(legacy, slot);
        profile["repositories"].as_array_mut().unwrap().pop();
        assert!(digest_for(&profile, "w", "a", &grammar, b"{}", true).is_err());
        assert!(digest(&profile, "w", "a", &grammar, b"{}").is_ok());
    }

    #[test]
    fn exact_policy_and_ordered_private_identities_are_bound() {
        let row = |name: &str| json!({"path":format!("/work/{name}"),"device":"1","inode":"3",
            "name":name,"branch":"main","commit":"a".repeat(40)});
        let mut profile = json!({"schema":"triai-selection/1","repositories":[row("a"),row("b")]});
        let grammar = "c".repeat(64);
        let bind = |p: &Value| digest(p, "ab", "c", &grammar, b"{}").unwrap();
        let expected = bind(&profile);
        assert_eq!(expected.len(), 64);
        assert_ne!(expected, digest(&profile, "a", "bc", &grammar, b"{}").unwrap());
        assert_ne!(expected, digest(&profile, "ab", "c", &grammar, b"{}\n").unwrap());
        assert_ne!(expected, digest(&profile, "ab", "c", &"d".repeat(64), b"{}").unwrap());
        for key in ["path","device","inode","name","branch","commit"] {
            let mut changed = profile.clone();
            changed["repositories"][1][key] = json!("replacement");
            assert_ne!(expected, bind(&changed));
        }
        profile["repositories"].as_array_mut().unwrap().reverse();
        assert_ne!(expected, bind(&profile));
        profile["repositories"][0]["extra"] = json!("?");
        assert!(digest(&profile, "ab", "c", &grammar, b"{}").is_err());
    }
}
