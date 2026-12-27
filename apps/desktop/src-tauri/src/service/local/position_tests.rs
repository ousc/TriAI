use super::*;

fn query() -> Value {
    json!({"id":"41","op":"query","args":{
        "workspace":"w","release":"a",
        "request":{"op":"select","relation":"R04","args":[null,"256"],"limit":2}
    }})
}

fn explain() -> Value {
    json!({"id":"42","op":"explain","args":{
        "workspace":"w","release":"a","view":"summary",
        "subject":{"relation":"R04","args":["12","256"]}
    }})
}

fn rows() -> Value {
    json!({"workspace":"w","release":"a","result":{
        "op":"select","rows":[["12","256"]],"next_cursor":null
    }})
}

fn summary() -> Value {
    json!({"workspace":"w","release":"a","rule_version":"triai/1","result":{
        "view":"summary","relation":"R04","args":["12","256"],
        "member":true,"honey_id":"a3".repeat(32)
    }})
}

#[test]
fn position_select_and_summary_share_one_read_only_channel() {
    let bridge = Bridge::configured(Some(PathBuf::from("/unused")), Some("w".into()));
    let (socket, peer) = UnixStream::pair().unwrap();
    for end in [&socket, &peer] {
        end.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    }
    *bridge.active().unwrap().channel.lock().unwrap() = Some(Channel { socket, limit: 0 });
    let worker = std::thread::spawn(move || {
        let (mut input, mut output) = triai_daemon::transport::accept(
            peer.try_clone().unwrap(), peer, true, |_| {},
        ).unwrap();
        for (expected, result) in [(query(), rows()), (explain(), summary())] {
            let request = input.receive().unwrap();
            assert_eq!(serde_json::to_value(&request).unwrap(), expected);
            output.respond(&Response::Success { id: request.id, result }).unwrap();
        }
    });
    for (frame, result) in [(query(), rows()), (explain(), summary())] {
        let expected = json!({"id":frame["id"],"result":result});
        let read = bridge.prepare_read(frame).unwrap();
        assert_eq!(read(), Ok(expected));
    }
    worker.join().unwrap();
    let mut replay = explain();
    replay["args"]["view"] = json!("replay");
    assert!(matches!(bridge.prepare_read(replay), Err(DENIED)));
    for op in ["position_source", "call_source"] {
        let frame = json!({"id":"43","op":op,"args":{
            "workspace":"w","release":"a","args":["12","256"],"honey_id":"a3".repeat(32)
        }});
        assert!(matches!(bridge.prepare_read(frame), Err(DENIED)));
    }
}

#[test]
fn position_rejects_unpinned_requests_and_mixed_release_replies() {
    let session = Session::new(PathBuf::from("/unused"), "w".into());
    for (frame, result) in [(query(), rows()), (explain(), summary())] {
        let mut unpinned = frame.clone();
        unpinned["args"].as_object_mut().unwrap().remove("release");
        assert_eq!(session.register(unpinned).unwrap_err(), DENIED);
        let mut foreign = frame.clone();
        foreign["args"]["workspace"] = json!("other");
        assert_eq!(session.register(foreign).unwrap_err(), DENIED);

        let req = session.register(frame).unwrap();
        for (path, wrong) in [
            ("/workspace", "other"), ("/release", "b"),
            ("/rule_version", "triai/2"), ("/result/view", "replay"),
        ] {
            let mut changed = result.clone();
            let Some(field) = changed.pointer_mut(path) else { continue };
            *field = json!(wrong);
            let reply = Response::Success { id: req.id.clone(), result: changed };
            assert_eq!(checked(&req, reply), Err("BAD_FRAME"), "{path}");
        }
        let reply = Response::Success { id: "99".into(), result };
        assert_eq!(checked(&req, reply), Err("BAD_FRAME"));
    }
}
