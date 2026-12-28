//! Versioned structural keys. Encode the lowered form, not printed IR names
//! or Rust Debug strings. Positions and aggregate boundaries are significant.
use super::{Key, Sha256, Digest, hex, key, s04::{self, abi::{Layout, Passing, Shape, Signature, Slot}}};

fn integer(h: &mut Sha256, value: usize) {
    h.update((value as u64).to_be_bytes());
}

fn text(h: &mut Sha256, value: &str) {
    integer(h, value.len());
    h.update(value.as_bytes());
}

fn layout(h: &mut Sha256, value: &Layout) {
    integer(h, value.size);
    integer(h, value.alignment);
    match &value.shape {
        Shape::Scalar(name) => { h.update([0]); text(h, name); }
        Shape::Pointer => h.update([1]),
        Shape::Array(n, item) => { h.update([2]); integer(h, *n); layout(h, item); }
        Shape::Record(fields) => {
            h.update([3]);
            integer(h, fields.len());
            for (at, item) in fields { integer(h, *at); layout(h, item); }
        }
    }
}

fn parameter(h: &mut Sha256, slot: &Slot) {
    integer(h, slot.formal);
    match slot.input {
        Some(i) => { h.update([1]); integer(h, i); }
        None => h.update([0]),
    }
    h.update([match slot.passing {
        Passing::Value => 0, Passing::Address => 1,
        Passing::ByVal => 2, Passing::ReturnBuffer => 3,
    }]);
    layout(h, &slot.representation);
    match &slot.pointee {
        Some(value) => { h.update([1]); layout(h, value); }
        None => h.update([0]),
    }
    integer(h, slot.required_alignment.unwrap_or(0));
    text(h, slot.register.unwrap_or(""));
}

fn extension(raw: &str) -> Option<u8> {
    let mut mode = 0;
    for token in raw.split_ascii_whitespace() {
        let next = match token {
            "signext" => 1, "zeroext" => 2, _ => continue,
        };
        if mode != 0 { return None; }
        mode = next;
    }
    Some(mode)
}

// A comma inside an aggregate or attribute does not advance the ABI slot.
fn extensions(raw: &str) -> Option<Vec<u8>> {
    if raw.trim().is_empty() { return Some(Vec::new()); }
    let mut values = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (index, byte) in raw.bytes().enumerate() {
        match byte {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' | b'>' => depth = depth.checked_sub(1)?,
            b',' if depth == 0 => {
                values.push(extension(&raw[start..index])?);
                start = index + 1;
            }
            _ => {}
        }
    }
    if depth != 0 { return None; }
    values.push(extension(&raw[start..])?);
    Some(values)
}

pub(super) fn keys(
    inventory: &s04::Inventory, function: &s04::Function, sig: &Signature,
) -> Option<[Key; 3]> {
    if sig.variadic { return None; }
    let modes = extensions(&function.parameters)?;
    if modes.len() != sig.slots.len() { return None; }
    let mut args = Sha256::new();
    args.update(b"triai/native/layout/1");
    integer(&mut args, sig.slots.len());
    let mut result = Sha256::new();
    result.update(b"triai/native/return/1");
    result.update([extension(&function.result)?]);
    if let Some(direct) = &sig.direct_result {
        result.update([1]);
        layout(&mut result, direct);
    } else {
        result.update([0]);
    }
    for (slot, mode) in sig.slots.iter().zip(modes) {
        args.update([mode]);
        parameter(&mut args, slot);
        if slot.passing == Passing::ReturnBuffer {
            result.update([2]);
            parameter(&mut result, slot);
        }
    }
    Some([
        key("native-abi", inventory.target, &[&inventory.triple, &function.convention]),
        key("native-layout", inventory.target, &[&hex(args.finalize().into())]),
        key("native-return", inventory.target, &[&hex(result.finalize().into())]),
    ])
}
