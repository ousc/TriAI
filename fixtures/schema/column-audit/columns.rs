//! Independent comparison of generated names, documented signatures and Lean witnesses.
use std::collections::BTreeMap;
use triai_core::{SIGNATURES, incremental::Projection, package::{Error, KEYED, Nat}};

const SCHEMA: &str = include_str!("../../../spec/schema.md");
const AUDIT: &str = include_str!("../../../spec/field-audit.md");
const FIELD: &str = include_str!("../../../lean/TriAI/FieldWitness.lean");
const INTEROP: &str = include_str!("../../../lean/TriAI/Interop.lean");
const VIEWS: &str = include_str!("../../../lean/Projection.lean");

fn signatures() -> impl Iterator<Item=(&'static str,Vec<&'static str>)> {
    SIGNATURES.lines().map(|s| {
        let (name, params) = s.strip_suffix(')').unwrap().split_once('(').unwrap();
        (name, params.split(", ").collect())
    })
}

fn audit(columns: &str) -> Result<(),String> {
    let mut witnesses = 0;
    let mut views = 0;
    let mut seen = BTreeMap::new();
    for (name,params) in signatures() {
        let signature = format!("{}({})",name,params.join(", "));
        let key = if KEYED.contains(&name) {"首列唯一"} else {"整行"};
        let prefix = format!("| <a id=\"{name}\"></a>`{signature}` | {key} |");
        if !SCHEMA.lines().any(|line| line.starts_with(&prefix)) {
            return Err(format!("{name}: schema mismatch"));
        }
        let prefix = format!("| [{name}](schema.md#{name}) |");
        let line = columns.lines().find(|s| s.starts_with(&prefix)).ok_or(name)?;
        let entries = line.split('|').nth(3).unwrap().trim().split(" · ").collect::<Vec<_>>();
        if entries.len() != params.len() {return Err(name.into());}
        for (i,(column, entry)) in params.iter().zip(entries).enumerate() {
            let slot = format!("{name}.{i}");
            // The generated signature uses the first rule occurrence, including
            // literal constants. The audit describes the role of each slot.
            let column = match (name, i, *column) {
                ("gateValue", 2, "1") => "value",
                ("mappingRecord", 3, "1") => "sign",
                ("syntaxChild", 1, "2") | ("tokenRole", 1, "3") => "role",
                (_, _, original) => original,
            };
            let note = entry.strip_prefix(&format!("`{i} {column}` ")).ok_or_else(|| slot.clone())?;
            let basis = if let Some(theorem) = note.strip_prefix('[') {
                let (id, path) = theorem.split_once("](").unwrap();
                match path {
                    "../lean/TriAI/FieldWitness.lean)" => {
                        assert!(FIELD.contains(&format!("theorem {id} : Witness \"{name}\" {i} ")));
                    }
                    "../lean/TriAI/Interop.lean)" => {
                        let statement = INTEROP.split_once(&format!("theorem {id} :")).unwrap().1;
                        assert!(statement.trim_start().starts_with(&format!("project \"{name}\" {i} ")));
                    }
                    _ => return Err(slot),
                }
                witnesses += 1;
                id
            } else if note == "—" {
                "unproven"
            } else {
                let lemma = match (name,i) {
                    ("refAt",1) => "branchProjection",
                    ("manifestAt",1) => "manifestProjection",
                    ("byteSize",1) => "lengthView",
                    _ => return Err(slot),
                };
                assert!(VIEWS.contains(&format!("theorem {lemma} ")));
                views += 1;
                lemma
            };
            assert!(seen.insert(slot,(column.to_string(),basis.to_owned())).is_none());
        }
    }
    assert_eq!((seen.len(),witnesses,views),(425,18,3));
    for (slot,(name,basis)) in seen { eprintln!("{slot} {name} {basis}"); }
    Ok(())
}

#[test]
fn column_positions_are_not_inferred_from_read_sets() {
    audit(AUDIT).unwrap();
    let swapped = AUDIT.replace("`0 receiver` — · `1 ctx`", "`0 ctx` — · `1 receiver`");
    assert_eq!(audit(&swapped).unwrap_err(),"accepts.0");
}

#[test]
fn duplicate_rows_and_conflicting_tails_are_different() {
    let mut keyed = 0;
    for (name,params) in signatures() {
        let row = (name.to_owned(), vec![Nat::from(0); params.len()]);
        let ids = vec![Nat::from(0),Nat::from(1)];
        let projection = Projection::new(ids.clone(),vec![row.clone(),row.clone()]).unwrap();
        assert_eq!(projection.rows(),std::slice::from_ref(&row));
        if params.len() < 2 {continue;}
        let mut other = row.clone();
        *other.1.last_mut().unwrap() = Nat::from(1);
        let result = Projection::new(ids,vec![row,other]);
        if KEYED.contains(&name) {
            keyed += 1;
            assert_eq!(result,Err(Error::InvalidBase),"{name}");
        } else {
            assert_eq!(result.unwrap().rows().len(),2,"{name}");
        }
    }
    assert_eq!(keyed,12);
}
