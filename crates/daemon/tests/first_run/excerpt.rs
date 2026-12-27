use super::*;

/// Each fixture has one flat local declaration and one invocation. Select a
/// candidate from archived facts only. The storage reader must independently
/// prove R18 and replay the honey before disclosing any bytes.
pub(super) fn verify(
    pin: &triai_store::catalog::snapshot::Snapshot,
    grant: &triai_core::session::Grant,
) {
    let package = pin.package(grant).unwrap();
    let mut remaining = BTreeSet::from([APP, LIB]);
    let file_of = |id: &Nat| {
        let mut ranges = package
            .rows
            .iter()
            .filter(|(table, fields)| table == "rangeAt" && fields.first() == Some(id));
        let file = ranges.next().expect("missing occurrence range").1[1].clone();
        assert!(ranges.next().is_none(), "ambiguous occurrence range");
        file
    };
    for ((_, fields), object, lo, hi, _) in package.sources.iter().filter(|s| s.0.0 == "calleeName")
    {
        let [site, reference] = fields.as_slice() else {
            panic!("invalid calleeName")
        };
        let file = file_of(site);
        assert_eq!(file_of(reference), file);
        let mut scopes = package
            .rows
            .iter()
            .filter(|(table, row)| table == "completeScope" && row.get(1) == Some(reference));
        let target = &scopes.next().expect("uncertified lookup").1[0];
        assert!(scopes.next().is_none(), "ambiguous target");
        let mut methods = package
            .rows
            .iter()
            .filter(|(table, row)| table == "staticMethod" && file_of(&row[0]) == file);
        let implementation = &methods.next().expect("missing static method").1[0];
        assert!(methods.next().is_none(), "ambiguous local declaration");
        let args = [target.clone(), site.clone(), implementation.clone()];
        let envelope = export(pin, grant, "R18", &args, BUDGET)
            .unwrap()
            .encode()
            .unwrap();
        assert!(
            triai_store::honey::verify::verify(pin, grant, "R18", &args, &envelope, BUDGET)
                .unwrap()
        );
        let detached = Honey::decode(&envelope).unwrap();
        assert!(detached.replay(BUDGET).unwrap());
        assert!(
            detached
                .projection()
                .sources
                .iter()
                .any(|s| s.0.0 == "calleeName"
                    && &s.0.1 == fields
                    && &s.1 == object
                    && &s.2 == lo
                    && &s.3 == hi)
        );
        let excerpt = triai_store::honey::call_source::read(pin, grant, &args, BUDGET).unwrap();

        let original = package
            .objects
            .iter()
            .find(|(id, _)| id == object)
            .unwrap()
            .1
            .as_slice();
        assert!(remaining.remove(original), "duplicate or unexpected source");
        // Locate the invocation independently of the stored ranges. The
        // preceding declaration also spells lookup, and comments are UTF-8.
        let call = b"lookup(id)";
        let mut matches = original
            .windows(call.len())
            .enumerate()
            .filter_map(|(offset, text)| (text == call).then_some(offset));
        let start = matches.next().expect("missing invocation");
        assert!(matches.next().is_none());
        let end = start + b"lookup".len();
        assert_eq!((num(lo), num(hi)), (start, end));
        assert_eq!((excerpt.start, excerpt.end), (start, end));
        assert_eq!(excerpt.bytes, b"lookup");
        assert_eq!(excerpt.bytes, &original[start..end]);
    }
    assert!(remaining.is_empty(), "missing archived invocation");
}
