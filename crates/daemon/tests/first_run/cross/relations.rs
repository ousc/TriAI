//! Locate both ends from archived parser spans, independently of the import
//! graph. In particular the import list also contains the string "lookup".
use super::*;
use triai_core::package::ObjectId;

fn one<T>(mut items: impl Iterator<Item = T>, label: &str) -> T {
    let result = items.next().unwrap_or_else(|| panic!("missing {label}"));
    assert!(items.next().is_none(), "ambiguous {label}");
    result
}

fn anchor<'a>(
    p: &'a Package,
    bytes: &[u8],
    context: &[u8],
    token: &[u8],
) -> (&'a Nat, &'a Nat) {
    assert!(context.starts_with(token));
    let start = one(
        bytes.windows(context.len()).enumerate()
            .filter_map(|(index, window)| (window == context).then_some(index)),
        "source context",
    );
    let (object, _) = one(
        p.objects.iter().filter(|(_, body)| body.as_slice() == bytes),
        "archived source",
    );
    let ObjectId::Number(blob) = object else { panic!("unnumbered source") };
    one(
        p.sources.iter().filter_map(|((name, row), source, lo, hi, _)| {
            if name != "rangeAt" || source != object || num(lo) != start || num(hi) != start + token.len() {
                return None;
            }
            let [occurrence, file, left, right] = row.as_slice() else { panic!("malformed rangeAt") };
            assert_eq!((left, right), (lo, hi));
            assert!(p.rows.iter().any(|(n, a)| n == "fileIn" && a[1] == *file && a[3] == *blob));
            Some((occurrence, file))
        }),
        "parser anchor",
    )
}

pub(super) fn verify(p: &Package, complete: bool) {
    let plan = Plan::embedded().unwrap();
    let query = BoundQuery::new(&p.release, Some(p), &plan, BUDGET).unwrap();
    let target = one(
        p.rows.iter().filter(|(n, _)| n == "validTarget").map(|(_, row)| &row[0]),
        "build target",
    );
    let (owner, app) = anchor(p, APP, b"resolve(id:", b"resolve");
    let (site, site_file) = anchor(p, APP, b"lookup(id)", b"lookup(id)");
    let (reference, ref_file) = anchor(p, APP, b"lookup(id)", b"lookup");
    let (declaration, lib) = anchor(p, LIB, b"lookup(id:", b"lookup");
    assert_eq!((site_file, ref_file), (app, app));
    assert_ne!(app, lib);
    let scope = |occurrence: &Nat| one(
        p.rows.iter().filter(|(n, a)| n == "lexical" && a[0] == *occurrence).map(|(_, a)| &a[1]),
        "lexical scope",
    );
    let local = scope(reference);
    let imported = scope(declaration);
    assert_ne!(local, imported);
    // R08 also allows a lexical parent. Require the explicit import kind.
    assert!(p.rows.iter().any(|(n, a)| n == "scopeLink" && a[0] == *local
        && a[1] == Nat::from(1) && a[2] == *imported));
    assert_eq!(p.rows.iter().any(|(n, a)| n == "completeScope"
        && a[0] == *target && a[1] == *reference), complete);
    assert!(p.rows.iter().any(|(n, a)| n == "calleeName" && a[0] == *site && a[1] == *reference));

    // Enumerate the open endpoint rather than asking only whether a known
    // tuple exists. A duplicate target in either repository must fail.
    let owners = query.select("R14", &format!("[{target},null,{site}]")).unwrap();
    assert_eq!(owners, vec![vec![target.clone(), owner.clone(), site.clone()]]);
    for (relation, from, to, expected) in [
        ("R08", local, imported, true),
        ("R09", reference, declaration, true),
        ("R10", reference, declaration, complete),
        ("R18", site, declaration, complete),
    ] {
        let rows = query.select(relation, &format!("[{target},{from},null]")).unwrap();
        if expected {
            assert_eq!(rows, vec![vec![target.clone(), from.clone(), to.clone()]], "{relation}");
        } else {
            assert!(rows.is_empty(), "{relation} resolved an uncertified reference");
        }
    }
    assert!(!query.ask(&format!(r#"["atom","R08",{target},{imported},{local}]"#)).unwrap());
}
