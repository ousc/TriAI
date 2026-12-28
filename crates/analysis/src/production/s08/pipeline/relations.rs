//! Only query version-qualified, already published field facts. A sender's
//! reachable receiver via some other operation is not this exchange.
use super::*;
use crate::runtime::fields::wire;
use triai_core::{interpreter::Evaluator,package::identity_key,plan::Plan};

fn has(package:&Package,name:&str,values:&[&Nat])->bool {
    let args=values.iter().map(|n|(**n).clone()).collect();
    package.rows.binary_search(&(name.to_owned(),args)).is_ok()
}

fn route(p:&Package,c:&Coordinates,sender:&Nat,receiver:&Nat,op:&Nat)->bool {
    let ctx=&c.context;
    has(p,"inDeployment",&[ctx,&c.deployment]) && has(p,"emits",&[sender,ctx])
        && has(p,"accepts",&[receiver,ctx]) && p.rows.iter().any(|(name,args)|name=="route"
            && matches!(args.as_slice(),[deploy,operation,from,to,gate] if deploy==&c.deployment
                && operation==op && from==sender && to==receiver
                && has(p,"gateValue",&[gate,ctx,&Nat::from(1)])))
}

pub(super) fn check(req:&Request<'_>,snapshot:&[u8],checked:&link::Checked<'_>,
    replay:&verify::Replay,release:&Release<'_>,missing:&mut BTreeSet<String>)->Result<BTreeSet<Row>> {
    let p=release.package;
    p.verify_evidence(release.seal).map_err(|_|Error::Invalid)?;
    let mut anchors=p.sources.iter().filter(|s|s.0.0=="validTarget");
    let anchor=anchors.next().ok_or(Error::Invalid)?;
    if p.release!=req.publication.release || anchors.next().is_some()
        || anchor.4!=identity_key(&["inventory","1"])
        || !p.objects.iter().any(|(o,b)|o==&anchor.1 && b.as_slice()==snapshot)
    { return Err(Error::Invalid); }
    let c=release.coordinates;
    if c.operation.0!="~runtime-rpc-operation" || c.sender.endpoint==c.receiver.endpoint {
        return Err(Error::Invalid);
    }
    let map:BTreeMap<_,_>=p.dictionary.iter().map(|(n,k,v)|((k,v),n)).collect();
    let id=|k:&Key|map.get(&(&k.0,&k.1)).copied().ok_or(Error::Invalid);
    let sender=id(&c.sender.endpoint)?;
    let receiver=id(&c.receiver.endpoint)?;
    let op=id(&c.operation)?;
    let plan=Plan::embedded().map_err(|_|Error::Invalid)?;
    let eval=Evaluator::new(&plan,&p.ids,&p.rows,req.budget).map_err(|_|Error::Limit)?
        .with_cancellation(req.cancel);
    let query=|name:&str,args:&[Nat]|eval.member(name,args).map_err(|_|Error::Limit);
    let mut rows=BTreeSet::new();
    let mut slots=[BTreeMap::new(),BTreeMap::new()];
    for (i,codec) in checked.codecs().into_iter().enumerate() {
        let Codec::Tagged{inventory,scope}=codec else { return Err(Error::Invalid) };
        let version=if i==0 { &c.sender } else { &c.receiver };
        if inventory.messages[scope].fields.len()>4096 { return Err(Error::Limit); }
        for (&number,field) in &inventory.messages[scope].fields {
            let kind=format!("TYPE_{}",field.ty.to_ascii_uppercase());
            let (proto,group,key)=wire::keys(&c.operation,&version.version,
                &version.descriptor_sha256,scope,number,&field.name,&kind);
            let (Ok(proto),Ok(group),Ok(field))=(id(&proto),id(&group),id(&key)) else {
                missing.insert(format!("slot/{i}/{number}"));
                continue;
            };
            let tag=Nat::from(u64::from(number));
            let args=vec![proto.clone(),field.clone(),tag.clone()];
            if has(p,"recordBody",&[proto,group]) && has(p,"fieldSlot",&[group,&tag,field])
                && query("R30",&args)? {
                rows.insert(("R30".into(),args));
                slots[i].insert(number,(proto,field));
            } else { missing.insert(format!("R30/{i}/{number}")); }
        }
    }
    let mut pairs=BTreeSet::new();
    for t in checked.transfers() {
        if !replay.passed.contains_key(&t.bytes.start) { continue; }
        let (link::Key::Tag{number:x,..},link::Key::Tag{number:y,..})=(&t.source,&t.target)
            else { return Err(Error::Invalid) };
        pairs.insert((*x,*y));
    }
    if pairs.is_empty() { return Ok(rows); }
    if !route(p,c,sender,receiver,op)
        || !query("R32",&[sender.clone(),op.clone(),Nat::from(0)])?
        || !query("R32",&[receiver.clone(),op.clone(),Nat::from(1)])?
        || !query("R33",&[sender.clone(),receiver.clone(),c.context.clone()])?
    {
        missing.insert("directed route".into());
        return Ok(rows);
    }
    for (x,y) in pairs {
        let (Some(&(proto,field)),Some(&(_,target)))=(slots[0].get(&x),slots[1].get(&y)) else { continue };
        let args=vec![field.clone(),receiver.clone()];
        if has(p,"sendsField",&[sender,proto,field])
            && has(p,"fieldMapping",&[sender,receiver,field,target])
            && has(p,"readsField",&[receiver,target]) && query("R35",&args)? {
            rows.insert(("R35".into(),args));
        } else { missing.insert(format!("R35/{x}/{y}")); }
    }
    Ok(rows)
}
