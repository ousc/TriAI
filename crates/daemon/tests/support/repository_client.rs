// The native test runner and separately built desktop use exactly the same
// production Client and assertions. Never grant access based on a test flag.
pub fn exercise(){
    for name in ["LD_LIBRARY_PATH","LD_PRELOAD","TRIAI_TEST_DESKTOP","TRIAI_TEST_DESKTOP_SHA256"]{
        assert!(std::env::var_os(name).is_none(),"unexpected inherited {name}");
    }
    let mut client=Client::inherited("w").expect("desktop management handshake");
    assert_eq!(client.repository(),"r");
    let request=|id:&str,args|Request{id:id.into(),op:OP.into(),args};
    let read=request("read",json!({"workspace":"w","repository":"r","action":"status"}));
    assert!(matches!(client.call(read).expect("status exchange"),Response::Success{..}));
    let forged=request("forged",json!({"workspace":"w","repository":"r","action":"status","caller":"desktop"}));
    assert!(matches!(client.call(forged).expect("forged caller rejection"),Response::Failure{error:Error::BadQuery,..}));
    let sync=request("sync",json!({"workspace":"w","repository":"r","action":"sync","revision":"1"}));
    assert!(client.call(sync).is_err(),"received a response after authorization was revoked");
}
