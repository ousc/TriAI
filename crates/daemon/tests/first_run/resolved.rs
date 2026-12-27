//! The two files spell the same call and declaration. Derive the expected
//! identities from their archived bytes, independently of the binding rows.
use super::*;
use triai_core::package::ObjectId;

fn unique<T>(mut matches: impl Iterator<Item = T>, what: &str) -> T {
    let item = matches.next().unwrap_or_else(|| panic!("missing {what}"));
    assert!(matches.next().is_none(), "ambiguous {what}");
    item
}

fn anchored<'a>(p: &'a Package, object: &ObjectId, file: &Nat, span: Range<usize>) -> &'a Nat {
    unique(
        p.sources
            .iter()
            .filter_map(|((name, row), blob, start, end, _)| {
                if name != "rangeAt"
                    || blob != object
                    || num(start) != span.start
                    || num(end) != span.end
                {
                    return None;
                }
                let [id, owner, lo, hi] = row.as_slice() else {
                    panic!("invalid rangeAt")
                };
                assert_eq!(owner, file);
                assert_eq!((lo, hi), (start, end));
                Some(id)
            }),
        "source anchor",
    )
}

pub(super) fn verify(p: &Package, complete: bool) {
    let plan = Plan::embedded().unwrap();
    let query = BoundQuery::new(&p.release, Some(p), &plan, BUDGET).unwrap();
    let target = unique(
        p.rows
            .iter()
            .filter(|(n, _)| n == "validTarget")
            .map(|(_, a)| &a[0]),
        "target",
    );
    let mut files = BTreeSet::new();
    let mut declarations = BTreeSet::new();
    let mut sites = BTreeSet::new();
    for bytes in [APP, LIB] {
        let (object, _) = unique(
            p.objects.iter().filter(|(_, b)| b.as_slice() == bytes),
            "source object",
        );
        let ObjectId::Number(blob) = object else {
            panic!("expected a numbered source object")
        };
        let file = unique(
            p.rows
                .iter()
                .filter(|(n, a)| n == "fileIn" && a[3] == *blob)
                .map(|(_, a)| &a[1]),
            "file for blob",
        );
        assert!(files.insert(file));

        // Only the declaration is followed by a typed parameter. The call
        // expression and its name start together but end at different bytes.
        let anchor = |pattern: &[u8], token: &[u8]| {
            assert!(pattern.starts_with(token));
            let start = unique(
                bytes
                    .windows(pattern.len())
                    .enumerate()
                    .filter_map(|(i, w)| (w == pattern).then_some(i)),
                "fixture token",
            );
            anchored(p, object, file, start..start + token.len())
        };
        let declaration = anchor(b"lookup(id:", b"lookup");
        let owner = anchor(b"resolve(id:", b"resolve");
        let site = anchor(b"lookup(id)", b"lookup(id)");
        let reference = anchor(b"lookup(id)", b"lookup");
        assert!(declarations.insert(declaration));
        assert!(sites.insert(site));
        let name = unique(
            p.rows
                .iter()
                .filter(|(n, a)| n == "calleeName" && a[0] == *site)
                .map(|(_, a)| &a[1]),
            "callee name",
        );
        assert_eq!(name, reference);
        assert_eq!(
            p.rows
                .iter()
                .any(|(n, a)| n == "completeScope" && a[0] == *target && a[1] == *reference),
            complete
        );

        let owners = query
            .select("R14", &format!("[{target},null,{site}]"))
            .unwrap();
        assert_eq!(
            owners,
            vec![vec![target.clone(), owner.clone(), site.clone()]]
        );
        for (relation, subject) in [("R10", reference), ("R18", site)] {
            // Leaving the target declaration unbound checks all candidates,
            // including the identically spelled declaration in the other repo.
            let rows = query
                .select(relation, &format!("[{target},{subject},null]"))
                .unwrap();
            if complete {
                assert_eq!(
                    rows,
                    vec![vec![target.clone(), subject.clone(), declaration.clone()]],
                    "{relation}"
                );
            } else {
                assert!(
                    rows.is_empty(),
                    "{relation} resolved without scope coverage"
                );
            }
        }
    }
    assert_eq!(
        sites.len(),
        p.rows.iter().filter(|(n, _)| n == "calleeName").count()
    );
}
