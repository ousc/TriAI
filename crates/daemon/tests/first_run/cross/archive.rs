use super::*;
use triai_core::package::ObjectId;
use triai_store::honey::{call_source, verify as verification};

fn unique<T>(mut items: impl Iterator<Item = T>) -> T {
    let item = items.next().expect("missing archived anchor");
    assert!(items.next().is_none(), "ambiguous archived anchor");
    item
}

fn offset(bytes: &[u8], pattern: &[u8]) -> usize {
    unique(
        bytes
            .windows(pattern.len())
            .enumerate()
            .filter_map(|(i, window)| (window == pattern).then_some(i)),
    )
}

// Start with the known bytes, independently of the relationship being tested.
// Verify both the provenance span and the rangeAt coordinates on that file.
fn anchor(p: &Package, object: &ObjectId, span: Range<usize>) -> Nat {
    let ObjectId::Number(blob) = object else {
        panic!("expected a numbered source blob")
    };
    let file = unique(
        p.rows
            .iter()
            .filter(|(table, row)| table == "fileIn" && row[3] == *blob)
            .map(|(_, row)| &row[1]),
    );
    unique(p.sources.iter().filter_map(|((name, row), id, lo, hi, _)| {
        if name != "rangeAt" || id != object || (num(lo)..num(hi)) != span {
            return None;
        }
        let [entity, owner, start, end] = row.as_slice() else {
            panic!("invalid archived range")
        };
        assert_eq!(owner, file);
        assert_eq!((start, end), (lo, hi));
        Some(entity.clone())
    }))
}

pub(super) fn verify(
    pin: &triai_store::catalog::snapshot::Snapshot,
    grant: &triai_core::session::Grant,
) {
    let package = pin.package(grant).unwrap();
    let object = |bytes: &[u8]| {
        unique(
            package.objects.iter().filter(|(_, data)| data.as_slice() == bytes)
                .map(|(id, _)| id),
        )
    };
    let app = object(APP);
    let lib = object(LIB);
    assert_ne!(app, lib);
    let target = unique(package.rows.iter().filter(|(name, _)| name == "validTarget")
        .map(|(_, row)| row[0].clone()));

    // The import, invocation and declaration all contain the spelling lookup.
    let call = offset(APP, b"lookup(id)");
    let decl = offset(LIB, b"lookup(id:");
    let caller = offset(APP, b"resolve(id:");
    let token = b"lookup";
    let site = anchor(package, app, call..call + b"lookup(id)".len());
    let name = anchor(package, app, call..call + token.len());
    let owner = anchor(package, app, caller..caller + b"resolve".len());
    let implementation = anchor(package, lib, decl..decl + token.len());
    assert_ne!(site, name);
    assert_ne!(name, implementation);
    assert_ne!(owner, implementation);
    let args = [target, site, implementation];
    let wire = export(pin, grant, "R18", &args, BUDGET).unwrap().encode().unwrap();
    let honey = Honey::decode(&wire).unwrap();
    assert!(honey.replay(BUDGET).unwrap());
    assert!(verification::verify(pin, grant, "R18", &args, &wire, BUDGET).unwrap());
    let proof = honey.projection();
    for (id, expected) in [(app, APP), (lib, LIB)] {
        let encoded = unique(proof.objects.iter().filter(|(k, _)| k == id).map(|(_, s)| s));
        assert_eq!(STANDARD.decode(encoded).unwrap(), expected);
    }
    let source = unique(proof.sources.iter().filter(|((table, row), _, _, _, _)| {
        table == "calleeName" && row[0] == args[1]
    }));
    assert_eq!(source.0.1[1], name);
    assert_eq!(&source.1, app);
    assert_eq!((num(&source.2), num(&source.3)), (call, call + token.len()));
    assert!(proof.sources.iter().any(|((table, row), id, lo, hi, _)| {
        table == "rangeAt" && row[0] == args[2] && id == lib
            && (num(lo), num(hi)) == (decl, decl + token.len())
    }));

    let excerpt = call_source::read(pin, grant, &args, BUDGET).unwrap();
    assert_eq!((excerpt.start, excerpt.end), (call, call + token.len()));
    assert_eq!(excerpt.bytes, token);
    assert_eq!(&APP[excerpt.start..excerpt.end], token);

    // A valid declaration in the caller's own file is still the wrong callee.
    let wrong = [args[0].clone(), args[1].clone(), owner];
    assert!(matches!(
        verification::verify(pin, grant, "R18", &wrong, &wire, BUDGET),
        Err(verification::Error::Mismatch(verification::Mismatch::Arguments))
    ));
    assert_eq!(
        call_source::read(pin, grant, &wrong, BUDGET),
        Err(call_source::Error::Mismatch)
    );
}
