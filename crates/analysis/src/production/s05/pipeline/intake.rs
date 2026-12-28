use super::*;
use std::sync::atomic::Ordering;

const MAX:usize=128*1024*1024;

fn read<T:serde::de::DeserializeOwned>(bytes:&[u8])->Result<T,Error> {
    serde_json::from_slice(bytes).map_err(|_|Error::Decode)
}

fn get(objects:&Objects,id:Id)->Result<&[u8],Error> {
    let raw=objects.get(&id).ok_or(Error::Stream)?;
    if hash(raw)!=id { return Err(Error::Stream); }
    Ok(raw)
}

fn put(objects:&mut Objects,left:&mut usize,raw:&[u8])->Result<Id,Error> {
    let id=hash(raw);
    if let std::collections::btree_map::Entry::Vacant(slot)=objects.entry(id) {
        *left=left.checked_sub(raw.len()).ok_or(Error::Limit)?;
        slot.insert(raw.to_vec());
    }
    Ok(id)
}

fn manifest(raw:&[u8])->Result<Manifest,Error> {
    if raw.len()>1024*1024 { return Err(Error::Limit); }
    let m:Manifest=read(raw)?;
    if m.format!="triai-s05/1" || m.site.trim().is_empty() || m.probes.len()>32
        || m.files().any(|file|file.path.split(|&b|b==b'/').any(|p|
            p.is_empty() || p==b"." || p==b".." || p.contains(&0) || p.eq_ignore_ascii_case(b".git")))
    { return Err(Error::Decode); }
    Ok(m)
}

fn evidence(raw:&[u8])->Result<Evidence,Error> {
    if raw.len()>8*1024*1024 { return Err(Error::Limit); }
    let e:Evidence=read(raw)?;
    if e.format!="triai-s05-evidence/1" || e.events.len()>65536 { return Err(Error::Decode); }
    Ok(e)
}

fn originals(e:&Evidence)->impl Iterator<Item=&Original> {
    e.events.iter().chain([&e.loader,&e.members,&e.receipt])
}

/// Capture the exact files and collector objects and immediately take the
/// same detached verification path used after the repository is removed.
pub fn produce(ctx:&mut Context<'_>,req:&Request<'_>,host:&impl Host,prior:Option<&Draft>)
    ->Result<Stage,Error> {
    match freeze(ctx,req)? {
        Frozen::Collect(missing)=>Ok(Stage::Collect(missing)),
        Frozen::Input {input,objects}=>replay(ctx,input,&objects,host,prior),
    }
}

pub fn freeze(ctx:&Context<'_>,req:&Request<'_>)->Result<Frozen,Error> {
    enabled(ctx.registry,ctx.environment)?;
    if ctx.cancel.load(Ordering::Relaxed) { return Err(Error::Limit); }
    let Some(raw)=req.capture.source(None,req.path) else {
        return Ok(Frozen::Collect(BTreeSet::from(["repository manifest".into()])));
    };
    let m=manifest(raw)?;
    let snapshot=req.capture.snapshot().archive(ctx.publication).map_err(|_|Error::Stream)?;
    let mut objects=Objects::new();
    let mut left=MAX;
    let mut missing=BTreeSet::new();
    let mut files=Vec::new();
    for file in m.files() {
        if let Some(bytes)=req.capture.source(file.slot.as_deref(),&file.path) {
            files.push(put(&mut objects,&mut left,bytes)?);
        } else {
            missing.insert(format!("source/{:?}/{:?}",file.slot,file.path));
        }
    }
    if req.evidence.is_empty() {
        missing.insert("collector inventory".into());
        return Ok(Frozen::Collect(missing));
    }
    let e=evidence(req.evidence)?;
    if e.events.is_empty() { missing.insert("lifecycle stream".into()); }
    let mut seen=BTreeSet::new();
    for item in originals(&e) {
        if !seen.insert(item.object) { continue; }
        if let Some(bytes)=req.logs.get(&item.object) {
            if put(&mut objects,&mut left,bytes)?!=item.object { return Err(Error::Stream); }
        } else {
            missing.insert(format!("collector/{:02x?}",item.object));
        }
    }
    if !missing.is_empty() { return Ok(Frozen::Collect(missing)); }
    let package=req.package.map(|p|put(&mut objects,&mut left,&encode(p)?)).transpose()?;
    let cut=Cut {format:"triai-s05-input/1".into(),path:req.path.to_vec(),files,
        snapshot:put(&mut objects,&mut left,&snapshot)?,
        manifest:put(&mut objects,&mut left,raw)?,
        evidence:put(&mut objects,&mut left,req.evidence)?,package};
    let input=put(&mut objects,&mut left,&encode(&cut)?)?;
    Ok(Frozen::Input {input,objects})
}

struct Attested<'a,H> {
    host:&'a H,
    invocation:&'a EventKey,
    receipt:RefCell<Option<verify::Receipt>>,
}

impl<H:Host> verify::Authority for Attested<'_,H> {
    fn event(&self,r:&Report)->bool { self.host.event(r) }
    fn receipt(&self,key:&EventKey,_:&verify::Lookup<'_>,_:&verify::Lookup<'_>)->Option<verify::Receipt> {
        if key!=self.invocation { return None; }
        self.receipt.take()
    }
    fn immutable(&self,parsed:&Parsed,r:Range<usize>)->Option<Range<usize>> {
        self.host.immutable(parsed,r)
    }
}

/// The same file in different mount slots is a different expression scope.
pub fn version(snapshot:&Snapshot,file:&File,bytes:&[u8])->Result<SourceVersion,Error> {
    let key=encode(&(&snapshot.inputs().workspace,snapshot.fingerprint(),file))?;
    Ok(SourceVersion {file:key,revision:format!("{:x}",Sha256::digest(bytes))})
}

fn parse(syntax:&mut Syntax,snapshot:&Snapshot,file:&File,bytes:&[u8])->Result<Parsed,Error> {
    let parsed=syntax.parse(version(snapshot,file,bytes)?,bytes,None).map_err(|_|Error::Decode)?;
    if !parsed.diagnostics().is_empty() { return Err(Error::Decode); }
    Ok(parsed)
}

fn queries(ctx:&Context<'_>,checked:&verify::Checked,keys:&verify::Coordinates,
    package:&[u8],snapshot:&[u8],host:&impl Host)->Result<verify::Relations,Error> {
    let p=ctx.history.preview(package,None).map_err(|_|Error::Stream)?;
    let mut anchors=p.sources.iter().filter(|s|s.0.0=="validTarget");
    let anchor=anchors.next().ok_or(Error::Stream)?;
    if anchors.next().is_some() || anchor.4!=identity_key(&["inventory","1"])
        || anchor.0.1.as_slice()!=std::slice::from_ref(&keys.target)
        || !p.objects.iter().any(|(key,bytes)|key==&anchor.1 && bytes.as_slice()==snapshot)
        || ctx.publication.release!=p.release { return Err(Error::Stream); }
    verify::relations(checked,&p,keys,host,ctx.budget,ctx.cancel).map_err(|e|match e {
        verify::Failure::Unauthorized=>Error::Unauthorized,
        verify::Failure::Archive=>Error::Stream,
        verify::Failure::Query(_)=>Error::Limit,
    })
}

pub fn replay(ctx:&mut Context<'_>,input:Id,objects:&Objects,host:&impl Host,prior:Option<&Draft>)
    ->Result<Stage,Error> {
    enabled(ctx.registry,ctx.environment)?;
    if !host.authorize(input,ctx.publication,ctx.environment) { return Err(Error::Unauthorized); }
    if ctx.cancel.load(Ordering::Relaxed) { return Err(Error::Limit); }
    let cut:Cut=read(get(objects,input)?)?;
    if cut.format!="triai-s05-input/1" || hash(&encode(&cut)?)!=input { return Err(Error::Stream); }
    let snapshot_bytes=get(objects,cut.snapshot)?;
    let snapshot=Snapshot::restore(snapshot_bytes,ctx.publication).map_err(|_|Error::Stream)?;
    let m=manifest(get(objects,cut.manifest)?)?;
    if cut.files.len()!=m.files().count() { return Err(Error::Stream); }
    let e=evidence(get(objects,cut.evidence)?)?;
    if e.events.is_empty() { return Err(Error::Stream); }
    let mut required=BTreeSet::from([input,cut.snapshot,cut.manifest,cut.evidence]);
    required.extend(&cut.files);
    required.extend(cut.package);
    required.extend(originals(&e).map(|o|o.object));
    let mut left=MAX;
    let mut materials=Objects::new();
    for id in required {
        let bytes=get(objects,id)?;
        left=left.checked_sub(bytes.len()).ok_or(Error::Limit)?;
        materials.insert(id,bytes.to_vec());
    }
    let mut logs=BTreeMap::new();
    let mut decode=|r:&Original|->Result<Report,Error>{
        let bytes=materials.get(&r.object).ok_or(Error::Stream)?;
        let raw=logs.entry(r.object).or_insert_with(||Arc::<[u8]>::from(bytes.as_slice()));
        Report::decode(&r.header,raw.clone()).map_err(|_|Error::Decode)
    };
    let loader=decode(&e.loader)?;
    let members=decode(&e.members)?;
    let receipt=decode(&e.receipt)?;
    let events=e.events.iter().map(&mut decode).collect::<Result<Vec<_>,_>>()?;
    let body:verify::Receipt=receipt.declaration().map_err(|_|Error::Decode)?;
    let receiver=&body.receiver;
    if body.site!=m.site || receiver.build!=receipt.header().build
        || receiver.deployment!=receipt.header().deployment
        || !host.accepts(&e,&receipt,&loader,&members,&materials[&cut.files[2]],&snapshot)
    { return Err(Error::Unauthorized); }
    let authority=Attested {host,invocation:&e.invocation,receipt:RefCell::new(Some(body))};
    let a=parse(ctx.syntax,&snapshot,&m.loader.file,&materials[&cut.files[0]])?;
    let b=parse(ctx.syntax,&snapshot,&m.members.file,&materials[&cut.files[1]])?;
    let checked=verify::check(&events,&e.invocation,
        verify::Lookup {parsed:&a,expression:m.loader.expression.clone(),inventory:&loader},
        verify::Lookup {parsed:&b,expression:m.members.expression.clone(),inventory:&members},&authority)?;
    let site=hash(&encode(&("s05/site",&snapshot.inputs().workspace,&cut.path,&m.site))?);
    let empty=incremental::Index::default();
    let previous=prior.map(|p|&p.changes.current).unwrap_or(&empty);
    let changes=previous.checked(&checked,site)?;
    let live=changes.current.witnesses().contains_key(&e.invocation);
    let mut missing=BTreeSet::new();
    let mut gaps=Vec::new();
    if !live { missing.insert("retired receiver".into()); }
    if checked.receipt().writes.is_none() { missing.insert("property write coverage".into()); }
    if checked.receipt().hooks.is_none() { missing.insert("interception coverage".into()); }
    if checked.receipt().result.is_none() { missing.insert("return conversion".into()); }
    let trace=dispatch::trace(checked.history())?;
    for (key,gap) in trace.gaps { missing.insert(format!("event/{}/{gap:?}",key.sequence)); }
    if live && checked.unique_in_context().is_none() {
        gaps=host.gaps(&checked);
        if gaps.is_empty() { missing.insert("unresolved dispatch".into()); }
    }
    let relations=match (&e.coordinates,cut.package) {
        (Some(keys),Some(id)) if live=>{
            let r=queries(ctx,&checked,keys,&materials[&id],snapshot_bytes,host)?;
            if !r.binding { missing.insert("R10".into()); }
            if !r.dispatch { missing.insert("R18".into()); }
            if r.foreign==Some(false) { missing.insert("R31".into()); }
            Some(r)
        }
        _=>{ missing.insert("language binding".into()); None }
    };
    if ctx.cancel.load(Ordering::Relaxed) { return Err(Error::Limit); }
    let k=checked.invocation();
    let event=format!("{}/{}/{}/{}",k.run,k.instance,k.attempt,k.sequence);
    let r=&checked.receipt().receiver;
    let summary=encode(&("s05.checked/1",site,&event,&r.module,&r.revision,live,
        checked.candidates(),checked.unique_in_context(),relations.as_ref().map(|q|(q.binding,q.dispatch,q.foreign)),
        &missing,&gaps))?;
    let summary=put(&mut materials,&mut left,&summary)?;
    let mut positive=vec![
        Honey::Report {archive:input,scope:"s05.input".into()},
        Honey::Generated {archive:summary,scope:"s05.checked".into()},
        Honey::Report {archive:e.receipt.object,scope:"s05.receipt".into()},
    ];
    for (expr,file,parsed) in [(&m.loader,cut.files[0],&a),(&m.members,cut.files[1],&b)] {
        positive.push(Honey::Source {revision:parsed.version().revision.clone(),object:file,
            start:expr.expression.start as u64,end:expr.expression.end as u64});
    }
    for report in checked.history().sources(k) {
        positive.push(Honey::Runtime {archive:hash(report.raw()),scope:"s05.invoke".into(),
            run:k.run.to_string(),event:event.clone()});
    }
    let claim=Claim {input,proposition:Proposition::Observation,predicate:"s05.checked".into(),
        target:ctx.publication.target.fingerprint.clone(),context:event,
        arguments:vec![m.site,format!("{summary:02x?}")],
        conditions:vec![Condition {key:"generation".into(),
            value:format!("{}/{}/{}/{}",r.created.sequence,r.entered.sequence,r.loaded.sequence,r.acquired.sequence)}]};
    let observation=Observation::new(Record {
        producer:Producer {scene:"S05".into(),version:"1.0.0".into(),rule:"join".into(),rule_version:"1".into()},
        claim,status:Status::Observed,positive,negative:vec![],premises:vec![],missing:vec![],
        reads:materials.keys().map(|&object|Read::Point {object}).collect(),
    }).map_err(|_|Error::Stream)?;
    Ok(Stage::Ready(Box::new(Draft {
        checked,changes,environment:ctx.environment.clone(),relations,observation,materials,missing,gaps,
    })))
}
