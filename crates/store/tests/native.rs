//! Run with `cargo test --locked -p triai-store --features native --test native`.
//! Always exercises a real on-disk LadybugDB instance. No simulated backend.
use lbug::{Connection, Database, Error, SystemConfig, Value};
use std::path::Path;

type TestResult = Result<(), Box<dyn std::error::Error>>;
const REV: &str = "修订 '甲'";

fn open(path: &Path) -> Result<Database, Error> {
    Database::new(
        path,
        SystemConfig::default()
            .buffer_pool_size(128 << 20)
            .max_db_size(1 << 34)
            .max_num_threads(2)
            .throw_on_wal_replay_failure(true),
    )
}

fn insert(c: &Connection<'_>, id: i64, rev: &str, args: &str) -> Result<(), Error> {
    let mut stmt =
        c.prepare("CREATE (:Fact {fid: $fid, rev: $rev, pred: 'accepts', args: $args})")?;
    c.execute(
        &mut stmt,
        vec![
            ("fid", Value::Int64(id)),
            ("rev", Value::String(rev.into())),
            ("args", Value::String(args.into())),
        ],
    )?;
    Ok(())
}

fn facts(c: &Connection<'_>, rev: &str) -> Result<Vec<Vec<Value>>, Error> {
    let mut stmt =
        c.prepare("MATCH (f:Fact) WHERE f.rev = $rev RETURN f.fid, f.args ORDER BY f.fid")?;
    c.execute(&mut stmt, vec![("rev", Value::String(rev.into()))])?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Error::from)
}

fn expect_duplicate(result: Result<(), Error>, name: &str) {
    let err = result.expect_err("same logical key with a fresh physical id must fail");
    let message = err.to_string().to_lowercase();
    assert!(
        message.contains(name) && message.contains("duplicate key"),
        "{err}"
    );
}

#[test]
fn composite_key_commit_rollback_and_reopen() -> TestResult {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetACP() -> u32;
        }
        // SAFETY: GetACP takes no arguments and returns the process code page.
        assert_eq!(unsafe { GetACP() }, 65001, "missing UTF-8 process manifest");
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("知识 库.lbug");
    let args = "[256,18446744073709551615]";
    let expected = vec![vec![Value::Int64(1), Value::String(args.into())]];
    {
        let db = open(&path)?;
        let c = Connection::new(&db)?;
        c.query("CREATE NODE TABLE Fact(fid INT64, rev STRING, pred STRING, args STRING, PRIMARY KEY(fid))")?;
        c.query(
            "CREATE CONSTRAINT fact_key FOR (f:Fact) REQUIRE (f.rev, f.pred, f.args) IS UNIQUE",
        )?;
        c.query("BEGIN TRANSACTION")?;
        insert(&c, 1, REV, args)?;
        insert(&c, 2, "乙", args)?;
        c.query("COMMIT")?;
        expect_duplicate(insert(&c, 3, REV, args), "fact_key");
        assert_eq!(facts(&c, REV)?, expected);

        c.query("BEGIN TRANSACTION")?;
        insert(&c, 4, REV, "[257,0]")?;
        assert_eq!(facts(&c, REV)?.len(), 2);
        c.query("ROLLBACK")?;
        assert_eq!(facts(&c, REV)?, expected);
        #[cfg(windows)]
        eprintln!("native: committed and rolled back, closing Unicode database");
    }
    {
        #[cfg(windows)]
        eprintln!("native: first close complete, reopening Unicode database");
        let db = open(&path)?;
        let c = Connection::new(&db)?;
        assert_eq!(facts(&c, REV)?, expected);
        assert_eq!(
            facts(&c, "乙")?,
            vec![vec![Value::Int64(2), Value::String(args.into())]]
        );
        expect_duplicate(insert(&c, 5, REV, args), "fact_key");
        // A rolled-back insert must also leave no key in the unique index.
        insert(&c, 4, REV, "[257,0]")?;
        assert_eq!(facts(&c, REV)?.len(), 2);
    }
    dir.close()?;
    Ok(())
}

#[test]
fn first_argument_key_rejects_conflicting_tail() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = open(&dir.path().join("catalog.lbug"))?;
    let c = Connection::new(&db)?;
    c.query("CREATE NODE TABLE Keyed(fid INT64, rev STRING, pred STRING, arg0 STRING, args STRING, PRIMARY KEY(fid))")?;
    c.query("CREATE CONSTRAINT head_key FOR (f:Keyed) REQUIRE (f.rev, f.pred, f.arg0) IS UNIQUE")?;
    c.query("CREATE (:Keyed {fid:1, rev:'r1', pred:'byteSize', arg0:'256', args:'[256,4]'})")?;
    expect_duplicate(
        c.query("CREATE (:Keyed {fid:2, rev:'r1', pred:'byteSize', arg0:'256', args:'[256,8]'})")
            .map(drop),
        "head_key",
    );
    assert_eq!(
        c.query("MATCH (f:Keyed) RETURN f.args")?
            .collect::<Result<Vec<_>, _>>()?,
        vec![vec![Value::String("[256,4]".into())]]
    );
    Ok(())
}

#[test]
fn timeout_is_local_to_a_connection() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = open(&dir.path().join("timeout.lbug"))?;
    let c = Connection::new(&db)?;
    let peer = Connection::new(&db)?;
    // Bounded input arrays, expensive Cartesian aggregate, single output row.
    c.set_query_timeout(1);
    let result =
        c.query("UNWIND range(1, 20000) AS i UNWIND range(1, 20000) AS j RETURN sum((i+j) % 7)");
    assert!(
        matches!(result, Err(Error::FailedQuery(ref msg)) if msg.contains("Interrupted.")),
        "expected a query timeout, got {:?}",
        result.err()
    );
    c.set_query_timeout(0);
    for conn in [&peer, &c] {
        assert_eq!(
            conn.query("RETURN 42")?.collect::<Result<Vec<_>, _>>()?,
            vec![vec![Value::Int64(42)]]
        );
    }
    Ok(())
}
