//! SHA-256 Git object fixture. IDs below are local logical labels.
use sha2::{Digest, Sha256};
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn oid(kind: &str, bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(format!("{kind} {}\0", bytes.len()));
    hasher.update(bytes);
    hasher.finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(2 * bytes.len());
    for b in bytes {
        write!(&mut result, "{b:02x}").unwrap();
    }
    result
}

// Freeze the input as Git bytes, independently of the emitted fact table.
// The message contains a decoy parent line outside the commit header.
fn archive() -> Vec<Row> {
    let blobs = [b"old\n", b"new\n"].map(|bytes| oid("blob", bytes));
    let trees = blobs.map(|blob| [b"100644 lib-\xff.rs\0".as_slice(), &blob].concat());
    let tree_ids = trees.each_ref().map(|tree| hex(&oid("tree", tree)));
    let author =
        "author A <a@example.org> 1234567890 +0000\ncommitter A <a@example.org> 1234567890 +0000";
    let parents = tree_ids.each_ref().map(|tree| {
        hex(&oid(
            "commit",
            format!("tree {tree}\n{author}\n\nbase\n").as_bytes(),
        ))
    });
    let raw = format!(
        "tree {}\nparent {}\nparent {}\n{author}\n\nmerge\nparent {}\n",
        tree_ids[1], parents[0], parents[1], parents[1]
    );
    let merge = hex(&oid("commit", raw.as_bytes()));
    let refs = format!("{merge} refs/heads/main\n");
    let (tip, branch) = refs.trim_end().split_once(' ').unwrap();
    assert_eq!(branch, "refs/heads/main");
    let commits = [(&parents[0], 6), (&parents[1], 7), (&merge, 3)];
    let resolve = |id: &str| {
        commits
            .iter()
            .find(|(oid, _)| oid.as_str() == id)
            .unwrap()
            .1
    };
    let mut expected = vec![row("refAt", &[0, 1, 2, resolve(tip)])];
    let header = raw.split_once("\n\n").unwrap().0;
    let mut lines = header.lines();
    let tree = lines.next().unwrap().strip_prefix("tree ").unwrap();
    let selected = tree_ids.iter().position(|id| id == tree).unwrap();
    expected.push(row("treeOf", &[3, 4 + selected as u64]));
    for (position, id) in lines.filter_map(|s| s.strip_prefix("parent ")).enumerate() {
        expected.push(row("parentAt", &[3, position as u64, resolve(id)]));
    }
    for (index, tree) in trees.iter().enumerate() {
        let mut parts = tree.splitn(2, |b| *b == 0);
        let path = parts.next().unwrap().strip_prefix(b"100644 ").unwrap();
        assert_eq!(path, b"lib-\xff.rs");
        let id = parts.next().unwrap();
        let blob = blobs.iter().position(|b| b.as_slice() == id).unwrap();
        expected.push(row(
            "fileIn",
            &[4 + index as u64, index as u64, 2, 8 + blob as u64],
        ));
    }
    expected
}

fn unexpected(rows: &[Row]) -> Vec<&Row> {
    let expected = archive();
    rows.iter().filter(|r| !expected.contains(r)).collect()
}

#[test]
fn merge_keeps_parent_order_and_byte_exact_tree_entries() {
    let mut rows = vec![
        row("refAt", &[0, 1, 2, 3]),
        row("treeOf", &[3, 5]),
        row("parentAt", &[3, 0, 6]),
        row("parentAt", &[3, 1, 7]),
        row("fileIn", &[4, 0, 2, 8]),
        row("fileIn", &[5, 1, 2, 9]),
    ];
    assert_eq!(rows, archive());
    let plan = Plan::embedded().unwrap();
    let domain: Vec<_> = (0..=9).map(Nat::from).collect();
    let check = |facts: &[Row], name, args: &[u64]| {
        Evaluator::new(&plan, &domain, facts, 1_000_000)
            .unwrap()
            .member(name, &row(name, args).1)
            .unwrap()
    };
    assert!(check(&rows, "R01", &[0, 2, 3]));
    assert!(check(&rows, "R03", &[3, 1, 5]));
    assert!(check(&rows, "R03", &[3, 2, 9]));
    assert!(!check(&rows, "R03", &[3, 2, 8]));
    rows[2].1[2] = Nat::from(7);
    rows[3].1[2] = Nat::from(6);
    // Parent membership survives the swap. Only the source check detects it.
    assert!(check(&rows, "R03", &[3, 0, 6]));
    assert!(check(&rows, "R03", &[3, 0, 7]));
    assert_eq!(unexpected(&rows), vec![&rows[2], &rows[3]]);
    rows = archive();
    rows[5].1[3] = Nat::from(8);
    assert_eq!(unexpected(&rows), vec![&rows[5]]);
    assert!(check(&rows, "R03", &[3, 2, 8]));
}
