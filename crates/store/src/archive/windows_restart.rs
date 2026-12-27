//! Windows CI can terminate a process, not power-cycle the volume. Stop the
//! actual archive writer on both sides of MoveFileExW, then inspect the on-disk
//! namespace from an independent process before allowing any repair or retry.
use super::{Archive,ArchiveError,ObjectKey,ObjectRef};
use std::{
    collections::BTreeSet,fs,
    path::Path,
    process::{Child,Command,Stdio},
    time::{Duration,Instant},
};

const PHASE:&str="TRIAI_WINDOWS_ARCHIVE_PHASE";
const POINT:&str="TRIAI_WINDOWS_ARCHIVE_BOUNDARY";
const TIMEOUT:Duration=Duration::from_secs(60);
const BASE:&[u8]=b"previously acknowledged";
const DIR:&str="archive-原文";

pub(super) enum Boundary {
    Staged,
    Moved,
}

fn stop(at:&str){
    if std::env::var(POINT).unwrap()!=at {return}
    fs::write("waiting.tmp",at).unwrap();
    fs::rename("waiting.tmp","waiting").unwrap();
    // A controller crash must not leave a suspended child indefinitely.
    std::thread::sleep(TIMEOUT);
    panic!("controller did not terminate writer at {at}")
}

fn observe(point:Boundary){
    stop(match point {
        Boundary::Staged=>"before_move",
        Boundary::Moved=>"after_move",
    });
}

fn original()->Vec<u8>{
    (0..=255u8).cycle().take(131_077).collect()
}

fn reference(bytes:&[u8])->ObjectRef{
    ObjectRef{key:ObjectKey::primary(bytes),size:bytes.len() as u64}
}

async fn write(){
    let data=original();
    let mut archive=Archive::open(DIR).unwrap();
    archive.observe_move=Some(observe);
    let saved=archive.put(&data).await.unwrap();
    assert_eq!(saved,reference(&data));
    stop("acknowledged");
    // A repeated write loses the no-replace move against the existing
    // destination. Interrupt the real retry barrier before acknowledging it.
    archive.put_with_retry_sync(&data,|file|{
        file.sync_all()?;
        stop("retry_file_sync");
        Ok(())
    }).await.unwrap();
    panic!("writer never reached the requested boundary")
}

async fn inspect(){
    let point=std::env::var(POINT).unwrap();
    let pending=point=="before_move";
    let data=original();
    let prior=reference(BASE);
    let wanted=reference(&data);
    let mut found=BTreeSet::new();
    let mut siblings=Vec::new();
    for item in fs::read_dir(DIR).unwrap(){
        let item=item.unwrap();
        assert!(item.file_type().unwrap().is_file());
        let name=item.file_name().into_string().unwrap();
        if name.parse::<ObjectKey>().is_ok(){
            assert!(found.insert(name));
        }else{
            assert!(name.starts_with("pending-"),"unexpected entry: {name}");
            siblings.push(item.path());
        }
    }
    let mut expected=BTreeSet::from([prior.key.as_str().to_owned()]);
    if !pending {expected.insert(wanted.key.as_str().to_owned());}
    assert_eq!(found,expected);
    assert_eq!(siblings.len(),usize::from(pending));
    let archive=Archive::open(DIR).unwrap();
    archive.verify(&prior,BASE).await.unwrap();
    if pending {
        assert_eq!(fs::read(&siblings[0]).unwrap(),data);
        assert!(matches!(archive.read(&wanted).await,
            Err(ArchiveError::Storage(object_store::Error::NotFound{..}))));
    }else{
        archive.verify(&wanted,&data).await.unwrap();
    }
    println!("windows archive process restart: {point} objects={} pending={}",found.len(),siblings.len());
    // Only after inspecting the untouched namespace may the reader retry.
    assert_eq!(archive.put(&data).await.unwrap(),wanted);
    assert_eq!(archive.put(&data).await.unwrap(),wanted);
    drop(archive);
    let reopened=Archive::open(DIR).unwrap();
    reopened.verify(&prior,BASE).await.unwrap();
    reopened.verify(&wanted,&data).await.unwrap();
    if pending {assert_eq!(fs::read(&siblings[0]).unwrap(),data);}
    fs::write("verified",point).unwrap();
}

fn spawn(root:&Path,phase:&str,point:&str)->Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact","archive::windows_restart::windows_archive_process_restart","--nocapture"])
        .stdin(Stdio::null()).current_dir(root)
        .env(PHASE,phase).env(POINT,point).spawn().unwrap()
}

fn terminate(child:&mut Child){
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
}

#[tokio::test]
async fn windows_archive_process_restart(){
    match std::env::var(PHASE).as_deref(){
        Ok("writer")=>return write().await,
        Ok("inspect")=>return inspect().await,
        Ok(_)=>panic!("unexpected test process phase"),
        Err(_)=>(),
    }
    for point in ["before_move","after_move","acknowledged","retry_file_sync"]{
        let root=tempfile::tempdir().unwrap();
        let objects=root.path().join(DIR);
        fs::create_dir(&objects).unwrap();
        let initial=Archive::open(&objects).unwrap();
        assert_eq!(initial.put(BASE).await.unwrap(),reference(BASE));
        drop(initial);
        let mut child=spawn(root.path(),"writer",point);
        let waiting=root.path().join("waiting");
        let start=Instant::now();
        while !waiting.exists(){
            if let Some(status)=child.try_wait().unwrap(){panic!("writer exited before {point}: {status}")}
            if start.elapsed()>TIMEOUT{
                terminate(&mut child);
                panic!("writer failed to reach {point}")
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        terminate(&mut child);
        assert_eq!(fs::read_to_string(&waiting).unwrap(),point);
        let mut verifier=spawn(root.path(),"inspect",point);
        let start=Instant::now();
        loop {
            if let Some(status)=verifier.try_wait().unwrap(){
                assert!(status.success(),"verification failed at {point}: {status}");
                break
            }
            if start.elapsed()>TIMEOUT{
                terminate(&mut verifier);
                panic!("verification timed out at {point}")
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // Guard against a test-name change silently selecting zero tests.
        assert_eq!(fs::read_to_string(root.path().join("verified")).unwrap(),point);
    }
}
