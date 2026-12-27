//! Rebuild byteSize from archived bytes without decoding or normalizing them.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use triai_core::package::{Error, Package};

fn import(bytes: &[u8], size: usize) -> Result<Package, Error> {
    let row = json!(["byteSize", [256, size]]);
    let mut ids: Vec<_> = (0..=4).chain([bytes.len(), size, 256]).collect();
    ids.sort_unstable();
    ids.dedup();
    let input = json!({"schema":"triai/1","release":"bytes","parent":null,
  "ids":ids,"rows":[row],"dictionary":[[256,"file","[\"tree\",\"p\"]"]],
  "objects":[[256,STANDARD.encode(bytes)]],"sources":[[row,256,0,bytes.len(),"archive/1"]],"approvals":[]});
    Package::parse(&serde_json::to_vec(&input).unwrap())
}
#[test]
fn raw_length_is_recoverable_across_text_and_binary() {
    for bytes in [b"".as_slice(), b"a\0b", b"\xff\0", "蜜\r\n".as_bytes()] {
        let mut p = import(bytes, bytes.len()).unwrap();
        p.rows.clear();
        let archive = &p.objects[0].1;
        assert_eq!(import(archive, archive.len()).unwrap().rows.len(), 1);
    }
    assert_eq!(import("蜜".as_bytes(), 1), Err(Error::BadSource));
    assert_eq!(import(b"a\nb", 4), Err(Error::BadSource));
}
