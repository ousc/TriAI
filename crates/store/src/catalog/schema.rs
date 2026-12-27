//! Physical projection of the ordered logical signatures. One database belongs
//! to one workspace. A fact is always stored and exported as a complete tuple.
use super::{Error, Result};
use std::{collections::BTreeMap, sync::LazyLock};
use triai_core::{
    SIGNATURES,
    package::{self, KEYED, Nat, Row},
};

#[derive(Debug)]
pub struct Signature {
    pub roles: Vec<&'static str>,
    pub first_unique: bool,
}

static TABLES: LazyLock<BTreeMap<&str, Signature>> = LazyLock::new(|| {
    triai_core::check_catalog(SIGNATURES).expect("invalid embedded signatures");
    SIGNATURES
        .lines()
        .map(|line| {
            let (name, fields) = line.strip_suffix(')').unwrap().split_once('(').unwrap();
            let roles = fields.split(',').map(str::trim).collect();
            let first_unique = KEYED.contains(&name);
            (
                name,
                Signature {
                    roles,
                    first_unique,
                },
            )
        })
        .collect()
});

pub fn signature(name: &str) -> Result<&'static Signature> {
    TABLES
        .get(name)
        .ok_or_else(|| package::Error::InvalidBase.into())
}

pub fn encode(row: &Row) -> Result<String> {
    if signature(&row.0)?.roles.len() != row.1.len() {
        return Err(package::Error::InvalidBase.into());
    }
    serde_json::to_string(&row.1).map_err(|e| Error::Storage(Box::new(e)))
}

pub fn decode(name: &str, args: &str) -> Result<Row> {
    // Nat uses RawValue, preserving arbitrary precision throughout serde.
    let values: Vec<Nat> = serde_json::from_str(args).map_err(|_| Error::ReplayMismatch)?;
    let row = (name.to_string(), values);
    if encode(&row)? != args {
        return Err(Error::ReplayMismatch);
    }
    Ok(row)
}

#[cfg(feature = "native")]
pub mod native {
    use super::*;
    use lbug::{Connection, Value};

    pub fn install(c: &Connection<'_>) -> Result<()> {
        for ddl in [
            "CREATE NODE TABLE IF NOT EXISTS Fact(fid STRING, rev STRING, pred STRING, args STRING, PRIMARY KEY(fid))",
            "CREATE NODE TABLE IF NOT EXISTS Keyed(fid STRING, rev STRING, pred STRING, arg0 STRING, args STRING, PRIMARY KEY(fid))",
            "CREATE CONSTRAINT fact_key IF NOT EXISTS FOR (f:Fact) REQUIRE (f.rev, f.pred, f.args) IS UNIQUE",
            "CREATE CONSTRAINT head_key IF NOT EXISTS FOR (f:Keyed) REQUIRE (f.rev, f.pred, f.arg0) IS UNIQUE",
        ] {
            c.query(ddl)?;
        }
        Ok(())
    }

    // The physical key includes the entire tuple even in Keyed. A differing
    // tail collides only on the database's independent logical constraint.
    fn id(release: &str, row: &Row) -> Result<String> {
        serde_json::to_string(&(release, row)).map_err(|e| Error::Storage(Box::new(e)))
    }

    /// Caller owns the publication transaction and must roll back on error.
    pub fn append(c: &Connection<'_>, release: &str, rows: &[Row]) -> Result<()> {
        let mut full = c.prepare("CREATE (:Fact {fid:$fid, rev:$rev, pred:$pred, args:$args})")?;
        let mut head =
            c.prepare("CREATE (:Keyed {fid:$fid, rev:$rev, pred:$pred, arg0:$arg0, args:$args})")?;
        for row in rows {
            let mut params = vec![
                ("fid", Value::String(id(release, row)?)),
                ("rev", Value::String(release.into())),
                ("pred", Value::String(row.0.clone())),
                ("args", Value::String(encode(row)?)),
            ];
            if signature(&row.0)?.first_unique {
                params.push(("arg0", Value::String(row.1[0].to_string())));
                c.execute(&mut head, params)?;
            } else {
                c.execute(&mut full, params)?;
            }
        }
        Ok(())
    }

    /// The release must already be pinned. Empty fact sets are legitimate.
    pub fn read(c: &Connection<'_>, release: &str) -> Result<Vec<Row>> {
        let mut out = Vec::new();
        for (keyed, query) in [
            (
                false,
                "MATCH (f:Fact) WHERE f.rev=$rev RETURN f.fid, f.pred, f.args",
            ),
            (
                true,
                "MATCH (f:Keyed) WHERE f.rev=$rev RETURN f.fid, f.pred, f.args, f.arg0",
            ),
        ] {
            let mut stmt = c.prepare(query)?;
            for result in c.execute(&mut stmt, vec![("rev", Value::String(release.into()))])? {
                let record = result.map_err(lbug::Error::from)?;
                let [
                    Value::String(fid),
                    Value::String(name),
                    Value::String(args),
                    tail @ ..,
                ] = record.as_slice()
                else {
                    return Err(Error::ReplayMismatch);
                };
                let row = decode(name, args)?;
                if signature(name)?.first_unique != keyed
                    || id(release, &row)? != *fid
                    || (keyed
                        && !matches!(tail, [Value::String(first)] if *first == row.1[0].to_string()))
                {
                    return Err(Error::ReplayMismatch);
                }
                out.push(row);
            }
        }
        out.sort_unstable();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn corpus() -> Vec<Row> {
        TABLES
            .iter()
            .map(|(&name, spec)| {
                let values = (0..spec.roles.len())
                    .map(|i| {
                        let mut n = Nat::from(u64::MAX);
                        n.0 += i + 1;
                        n
                    })
                    .collect();
                (name.to_string(), values)
            })
            .collect()
    }

    #[test]
    fn physical_mapping_matches_all_roles_and_keys() {
        let spec = include_str!("../../../../spec/schema.md");
        let mut names = BTreeSet::new();
        let mut arities = BTreeSet::new();
        for line in spec.lines().filter(|line| line.starts_with("| <a id=")) {
            let signature_text = line.split('`').nth(1).unwrap();
            let (name, fields) = signature_text
                .strip_suffix(')')
                .unwrap()
                .split_once('(')
                .unwrap();
            let table = signature(name).unwrap();
            assert!(names.insert(name));
            assert_eq!(table.roles, fields.split(", ").collect::<Vec<_>>());
            assert_eq!(
                line.split('|').nth(2).unwrap().trim(),
                if table.first_unique {
                    "首列唯一"
                } else {
                    "整行"
                }
            );
            arities.insert(table.roles.len());
        }
        assert_eq!(arities, (1..=6).collect());
        assert_eq!(names.len(), 162);
        assert_eq!(TABLES.values().filter(|t| t.first_unique).count(), 12);
        assert_eq!(TABLES.values().map(|t| t.roles.len()).sum::<usize>(), 425);
        for row in corpus() {
            let args = encode(&row).unwrap();
            assert!(args.starts_with("[18446744073709551616"));
            assert_eq!(decode(&row.0, &args).unwrap(), row);
        }
        for args in ["[1]", "[1, 2]", "[2.0,1]", "[0,-1]", "[1,2,3]"] {
            assert!(decode("accepts", args).is_err());
        }
        assert!(decode("unknown", "[1]").is_err());
    }

    #[cfg(feature = "native")]
    #[test]
    fn all_signatures_and_contributions_reopen()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::sources::native as sources;
        use lbug::{Connection, Database, SystemConfig};
        use triai_core::package::ObjectId;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("知识.lbug");
        let open = || {
            Database::new(
                &path,
                SystemConfig::default()
                    .buffer_pool_size(128 << 20)
                    .max_num_threads(2)
                    .max_db_size(1 << 34),
            )
        };
        let rows = corpus();
        let entries: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.clone(),
                    ObjectId::Name("原文".into()),
                    Nat::from(0),
                    Nat::from(1),
                    "compiler".to_string(),
                )
            })
            .collect();
        let mut other = rows.clone();
        for row in &mut other {
            if signature(&row.0)?.first_unique {
                row.1[1] = Nat::from(10);
            }
        }
        {
            let db = open()?;
            let c = Connection::new(&db)?;
            native::install(&c)?;
            sources::install(&c)?;
            c.query("BEGIN TRANSACTION")?;
            native::append(&c, "a", &rows)?;
            sources::append(&c, "a", &rows, &entries)?;
            native::append(&c, "b", &other)?;
            c.query("COMMIT")?;
            for row in other
                .iter()
                .filter(|r| signature(&r.0).unwrap().first_unique)
            {
                let e = native::append(&c, "a", std::slice::from_ref(row)).unwrap_err();
                assert!(
                    format!("{e:?}").to_lowercase().contains("head_key"),
                    "{e:?}"
                );
            }
            assert!(native::append(&c, "a", &rows[..1]).is_err());
            let mut distinct = rows[0].clone();
            distinct.1[1] = Nat::from(10);
            native::append(&c, "b", &[distinct.clone()])?;
            other.push(distinct);
            other.sort_unstable();
        }
        let db = open()?;
        let c = Connection::new(&db)?;
        native::install(&c)?;
        let actual = native::read(&c, "a")?;
        assert_eq!(actual, rows);
        assert_eq!(native::read(&c, "b")?, other);
        let (records, index) = sources::read(&c, "a", &actual)?;
        assert_eq!(records, entries);
        assert!(index.facts().eq(rows.iter()));
        let origin = index.origins(&rows[0]).next().unwrap();
        assert_eq!(index.contributions(origin).count(), rows.len());
        let (empty, delta) = index.replace(std::slice::from_ref(origin), &[]);
        assert_eq!(empty.facts().count(), 0);
        assert_eq!(delta.removed.len(), rows.len());
        Ok(())
    }
}
