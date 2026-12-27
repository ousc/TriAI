//! Object-side preconditions for publication. No mock Head or alternate catalogue.
use std::fs;

use triai_store::archive::{Archive, ArchiveError, ObjectKey, ObjectRef};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn byte_exact_ranges_survive_reopen() -> TestResult {
    let dir = tempfile::Builder::new().prefix("蜜 归档").tempdir()?;
    let bytes = b"\xef\xbb\xbf\xe8\x9c\x9c\r\n\x00\xff";
    let object = Archive::open(dir.path())?.put(bytes).await?;
    let restored = ObjectRef {
        key: object.key.as_str().parse()?,
        size: object.size,
    };
    let archive = Archive::open(dir.path())?;
    archive.verify(&restored, bytes).await?;
    assert_eq!(archive.read_range(&restored, 3..6).await?, "蜜".as_bytes());
    assert_eq!(archive.read_range(&restored, 4..5).await?, &[0x9c][..]);
    assert!(archive.read_range(&restored, 10..10).await?.is_empty());
    for (lo, hi) in [(5, 4), (11, 11), (0, u64::MAX)] {
        assert!(matches!(
            archive.read_range(&restored, lo..hi).await,
            Err(ArchiveError::Range)
        ));
    }
    let empty = archive.put(&[]).await?;
    assert!(archive.read_range(&empty, 0..0).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn concurrent_writers_share_only_identical_bytes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let a = Archive::open(dir.path())?;
    let b = Archive::open(dir.path())?;
    let (first, second) = tokio::join!(a.put(b"abc"), b.put(b"abc"));
    let object = first?;
    assert_eq!(object, second?);
    assert_eq!(
        object.key.as_str(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_ne!(a.put(b"abd").await?, object);
    assert_ne!(a.put(b"a\nb").await?, b.put(b"a\r\nb").await?);
    assert_eq!(fs::read_dir(dir.path())?.count(), 4);
    Ok(())
}

#[tokio::test]
async fn corrupted_object_is_never_overwritten_or_partially_trusted() -> TestResult {
    let dir = tempfile::tempdir()?;
    let a = Archive::open(dir.path())?;
    let object = a.put(b"abcdef").await?;
    let path = dir.path().join(object.key.as_str());
    let mut wrong_length = object.clone();
    wrong_length.size += 1;
    assert!(matches!(
        a.read(&wrong_length).await,
        Err(ArchiveError::Integrity)
    ));
    assert!(matches!(
        a.verify(&object, b"abcde!").await,
        Err(ArchiveError::Integrity)
    ));

    // Corrupt a byte outside the requested range without changing the size.
    fs::write(&path, b"abcde!")?;
    assert!(matches!(
        a.read_range(&object, 0..3).await,
        Err(ArchiveError::Integrity)
    ));
    assert!(matches!(
        a.put(b"abcdef").await,
        Err(ArchiveError::Integrity)
    ));
    assert_eq!(fs::read(&path)?, b"abcde!");
    fs::remove_file(&path)?;
    assert!(matches!(
        a.read(&object).await,
        Err(ArchiveError::Storage(object_store::Error::NotFound { .. }))
    ));
    Ok(())
}

#[test]
fn catalogue_keys_cannot_address_arbitrary_paths() {
    let digest = "a".repeat(64);
    for invalid in [
        "../outside".to_owned(),
        format!("/{digest}"),
        format!("{digest}#1"),
        format!("{digest}-../{digest}"),
        digest.to_uppercase(),
        digest[..63].to_owned(),
    ] {
        assert!(matches!(
            invalid.parse::<ObjectKey>(),
            Err(ArchiveError::InvalidKey)
        ));
    }
}
