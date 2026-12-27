//! Reopen after an interrupted staging write. The staged bytes must never
//! resolve as an object or interfere with a later complete write.
use std::{fs, io::Write};
use triai_store::archive::{Archive, ArchiveError, ObjectRef};

#[tokio::test]
async fn failed_directory_entry_and_reopened_partial_object_are_never_acknowledged()
    -> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest,Sha256};
    let workspace=tempfile::tempdir()?;
    let root=workspace.path().join("objects");
    fs::create_dir(&root)?;
    let raw=b"complete";
    let digest=format!("{:x}",Sha256::digest(raw));
    let path=root.join(&digest);
    let expected=ObjectRef{key:digest.parse()?,size:raw.len() as u64};
    // A real namespace collision exercises the filesystem error from
    // installing the directory entry, rather than a simulated fsync failure.
    fs::create_dir(&path)?;
    let archive=Archive::open(&root)?;
    assert!(archive.put(raw).await.is_err());
    assert!(path.is_dir());
    drop(archive);
    fs::remove_dir(&path)?;
    let mut partial=fs::File::create_new(&path)?;
    partial.write_all(&raw[..3])?;
    partial.sync_all()?;
    drop(partial);
    let reopened=Archive::open(&root)?;
    assert!(matches!(reopened.read(&expected).await,Err(ArchiveError::Integrity)));
    assert!(matches!(reopened.put(raw).await,Err(ArchiveError::Integrity)));
    assert_eq!(fs::read(&path)?,&raw[..3]);
    // Only the test fixture removes the broken entry, never the archive.
    fs::remove_file(&path)?;
    assert_eq!(reopened.put(raw).await?,expected);
    drop(reopened);
    Archive::open(&root)?.verify(&expected,raw).await?;
    Ok(())
}

#[tokio::test]
async fn interrupted_staging_file_does_not_resolve() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let reference = ObjectRef {
        key: digest.parse()?,
        size: 3,
    };
    let partial = root.path().join(format!("{digest}#1"));
    let mut file = fs::File::create(&partial)?;
    file.write_all(b"ab")?;
    file.sync_all()?;
    drop(file);
    let archive = Archive::open(root.path())?;
    assert!(matches!(
        archive.read(&reference).await,
        Err(ArchiveError::Storage(object_store::Error::NotFound { .. }))
    ));
    assert_eq!(archive.put(b"abc").await?, reference);
    assert_eq!(fs::read(partial)?, b"ab");
    drop(archive);
    Archive::open(root.path())?
        .verify(&reference, b"abc")
        .await?;
    Ok(())
}

#[tokio::test]
async fn same_destination_and_unfinished_sibling() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("持久归档");
    fs::create_dir(&directory)?;
    let pending = directory.join("pending-1-0");
    fs::write(&pending, b"incomplete")?;
    let first = Archive::open(&directory)?;
    let second = Archive::open(&directory)?;
    let (one, two) = tokio::join!(first.put(b"stable"), second.put(b"stable"));
    let reference = one?;
    assert_eq!(reference, two?);
    assert_eq!(fs::read(&pending)?, b"incomplete");
    let completed = directory.join(reference.key.as_str());
    assert_eq!(fs::read(&completed)?, b"stable");
    drop((first, second));
    let reopened = Archive::open(&directory)?;
    reopened.verify(&reference, b"stable").await?;
    // A corrupt existing object must not be overwritten by the retry.
    fs::write(&completed, b"broken")?;
    assert!(matches!(reopened.put(b"stable").await, Err(ArchiveError::Integrity)));
    assert_eq!(fs::read(&completed)?, b"broken");
    Ok(())
}

/// Two independent invocations on a dedicated Windows test volume. Supply
/// TRIAI_POWER_DIRECTORY (an existing, empty directory) and TRIAI_POWER_PHASE
/// as "prepare" before an external power-cycle, then "verify" after reboot.
/// This probe does not shut down the host or infer that a reset occurred.
#[cfg(windows)]
#[tokio::test]
#[ignore = "external Windows power-cycle and independent reset record required"]
async fn windows_power_cycle() -> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    use std::collections::BTreeSet;
    use triai_store::archive::ObjectKey;
    let path = std::path::PathBuf::from(std::env::var_os("TRIAI_POWER_DIRECTORY").expect("dedicated directory"));
    let phase = std::env::var("TRIAI_POWER_PHASE")?;
    assert!(path.is_absolute() && path.is_dir());
    assert!(matches!(phase.as_str(), "prepare" | "verify"));
    let store = Archive::open(&path)?;
    let pending = path.join("pending-interrupted");
    if phase == "prepare" {
        assert_eq!(fs::read_dir(&path)?.count(), 0);
        let mut incomplete = fs::File::create_new(&pending)?;
        incomplete.write_all(b"incomplete")?;
        incomplete.sync_all()?;
    }
    let mut expected_entries=BTreeSet::new();
    for original in [b"".as_slice(), b"original\x00\xff", &[0x5a; 8193]] {
        let key = format!("{:x}", Sha256::digest(original));
        expected_entries.insert(key.clone());
        let expected = ObjectRef { key: key.parse()?, size: original.len() as u64 };
        if phase == "prepare" {
            assert_eq!(store.put(original).await?, expected);
            assert_eq!(store.put(original).await?, expected);
        }
        // Verify mode must not reconstruct even one missing entry.
        store.verify(&expected, original).await?;
        println!("{phase} key={key} bytes={}", expected.size);
    }
    let mut actual_entries=BTreeSet::new();
    let mut incomplete=0;
    for child in fs::read_dir(&path)? {
        let child=child?;
        assert!(child.file_type()?.is_file());
        let name=child.file_name().into_string().expect("archive names must be ASCII");
        if name.parse::<ObjectKey>().is_ok() {
            assert!(actual_entries.insert(name));
        }else{
            // Interrupted siblings may survive a power loss. They never
            // belong to the publishable set, whatever their byte count.
            assert!(name.starts_with("pending-") || name.contains('#'));
            incomplete+=1;
        }
    }
    assert_eq!(actual_entries,expected_entries);
    println!("{phase} verified={} unfinished={incomplete}",actual_entries.len());
    Ok(())
}
