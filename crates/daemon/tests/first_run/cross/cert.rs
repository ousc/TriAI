//! Closed authority for the single named import exercised here. The caller
//! authenticates grammar witnesses with SyntaxVerifier. Match the complete
//! inventory, syntax and semantic reports before closing this one lookup.
use super::*;
use triai_analysis::coverage::{Certificates,Evidence,Layer,Lookup};
use triai_core::package::{ObjectId,Source as Observation};

fn one<T>(mut it:impl Iterator<Item=T>)->Option<T>{
    let first=it.next()?;
    it.next().is_none().then_some(first)
}

fn resolve(p:&Package,key:&Key)->Option<Nat>{
    one(p.dictionary.iter().filter(|(_,kind,s)|kind==&key.0 && s==&key.1)).map(|v|v.0.clone())
}

struct Report{
    version:String,
    expected:BTreeSet<Observation>,
}
impl Report{
    fn new(version:String)->Self{Self{version,expected:BTreeSet::new()}}
    fn expect(&mut self,name:&str,args:&[&Nat],blob:&Nat,span:Range<usize>){
        let row=(name.into(),args.iter().map(|n|(*n).clone()).collect());
        self.expected.insert((row,ObjectId::Number(blob.clone()),(span.start as u64).into(),
            (span.end as u64).into(),self.version.clone()));
    }
    fn evidence(&self,p:&Package,layer:Layer,lookup:&Lookup,input:[u8;32])->Option<Evidence>{
        let observations=p.sources.iter().filter(|s|s.4==self.version).cloned().collect::<Vec<_>>();
        let complete=!observations.is_empty() && observations.iter().eq(self.expected.iter());
        let report_key=digest(&serde_json::to_vec(&(input,observations)).ok()?);
        Some(Evidence{lookup:lookup.clone(),layer,input,report_key,complete,producer_version:self.version.clone()})
    }
}

struct Unit{
    tag:String,
    blob:Nat,
    blob_key:Key,
    file:Nat,
    scope:Nat,
}
impl Unit{
    fn anchor(&self,p:&Package,syntax:&mut Report,role:&str,span:Range<usize>)->Option<(Nat,Key)>{
        let local=identity_key(&["1",&span.start.to_string(),&span.end.to_string(),role,"0"]);
        let occurrence=("occurrence".into(),identity_key(&[&self.tag,&self.blob_key.1,&local]));
        let pos=resolve(p,&occurrence)?;
        syntax.expect("rangeAt",&[&pos,&self.file,&(span.start as u64).into(),&(span.end as u64).into()],&self.blob,span);
        Some((pos,occurrence))
    }
}

pub(super) fn certify(p:&Package)->Option<Fact>{
    // A malformed, already certified or expanded input never inherits coverage.
    let encoded=serde_json::to_vec(p).ok()?;
    if Package::parse(&encoded).ok()?!=*p || p.objects.len()!=3 ||
        !p.sources.iter().map(|s|&s.0).eq(p.rows.iter()){return None}
    let (_,manifest_id,_,_,_)=one(p.sources.iter().filter(|s|s.0.0=="validTarget"))?;
    let ObjectId::Number(manifest)=manifest_id else{return None};
    let (_,raw)=one(p.objects.iter().filter(|(id,_)|id==manifest_id))?;
    if resolve(p,&key("manifest",&digest(raw)))?!=*manifest{return None}
    let record:serde_json::Value=serde_json::from_slice(raw).ok()?;
    let publication:Publication=serde_json::from_value(record.get("publication")?.clone()).ok()?;
    let snapshot=Snapshot::restore(raw,&publication).ok()?;
    let inputs=snapshot.inputs();
    let mount=inputs.dependencies.get("api")?;
    let dependency=snapshot.dependency("api")?;
    if publication.release!=p.release || inputs.root.repository!="app" ||
        inputs.dependencies.len()!=1 || mount.repository!="lib" ||
        mount.selection!=Selection::Commit(dependency.commit.clone()) ||
        !snapshot.root().changes.is_empty() || !dependency.changes.is_empty(){return None}
    let target_key=key("target",&snapshot.fingerprint());
    let target=resolve(p,&target_key)?;
    let mut build=Report::new(identity_key(&["inventory","1"]));
    build.expect("validTarget",&[&target],manifest,0..raw.len());
    let mut unit=|slot:Option<&str>,path:&str,bytes:&[u8],tree:&str|->Option<Unit>{
        let tag=serde_json::to_string(&(slot,path.as_bytes())).ok()?;
        let blob_key=key("blob",&digest(bytes));
        let blob=resolve(p,&blob_key)?;
        let (_,original)=one(p.objects.iter().filter(|(id,_)|id==&ObjectId::Number(blob.clone())))?;
        if original.as_slice()!=bytes{return None}
        let file_key=("file".into(),identity_key(&[&tag,&blob_key.1]));
        let file=resolve(p,&file_key)?;
        let scope=resolve(p,&("scope".into(),identity_key(&[&target_key.1,&file_key.1])))?;
        let tree=resolve(p,&key("tree",tree))?;
        let owner=resolve(p,&key("unit",&tag))?;
        let path=resolve(p,&key("path",&tag))?;
        build.expect("targetUnit",&[&target,&owner],manifest,0..raw.len());
        build.expect("memberOf",&[&owner,&file],manifest,0..raw.len());
        build.expect("buildPath",&[&owner,&file,&path],manifest,0..raw.len());
        build.expect("fileIn",&[&tree,&file,&path,&blob],manifest,0..raw.len());
        build.expect("byteSize",&[&blob,&(bytes.len() as u64).into()],&blob,0..bytes.len());
        Some(Unit{tag,blob,blob_key,file,scope})
    };
    let app=unit(None,"main.ets",APP,&snapshot.root().tree)?;
    let lib=unit(Some("api"),"api.ets",LIB,&dependency.tree)?;
    if app.scope==lib.scope || app.file==lib.file{return None}

    let root=std::str::from_utf8(APP).ok()?;
    let library=std::str::from_utf8(LIB).ok()?;
    let import=root.lines().next()?;
    let name=import.strip_prefix("import { ")?.strip_suffix(" } from './api'")?;
    if name!="lookup" || !library.starts_with("export function lookup(id:"){return None}
    let caller=root.find("resolve(id:")?;
    let call=root.find("lookup(id)")?;
    let declaration=library.find("lookup(id:")?;
    let reference_span=call..call+name.len();
    let declaration_span=declaration..declaration+name.len();
    let expression=call..call+"lookup(id)".len();
    let parser=&one(p.sources.iter().filter(|s|s.0.0=="calleeName"))?.4;
    let [tool,version]:[String;2]=serde_json::from_str(parser).ok()?;
    if tool!="triai-syntax" || version.is_empty(){return None}
    let mut syntax=Report::new(parser.clone());
    let (owner,_)=app.anchor(p,&mut syntax,"decl",caller..caller+"resolve".len())?;
    let (site,_)=app.anchor(p,&mut syntax,"call",expression.clone())?;
    let (reference,reference_key)=app.anchor(p,&mut syntax,"ref",reference_span.clone())?;
    let (decl,_)=lib.anchor(p,&mut syntax,"decl",declaration_span.clone())?;
    syntax.expect("calleeName",&[&site,&reference],&app.blob,reference_span.clone());
    syntax.expect("tokenRole",&[&site,&3.into()],&app.blob,expression.clone());

    let mut semantics=Report::new(identity_key(&["import-body","1"]));
    semantics.expect("scopeFile",&[&app.scope,&app.file],&app.blob,0..APP.len());
    semantics.expect("scopeFile",&[&lib.scope,&lib.file],&lib.blob,0..LIB.len());
    semantics.expect("scopeLink",&[&app.scope,&1.into(),&lib.scope],&app.blob,0..import.len());
    semantics.expect("enclosing",&[&site,&owner],&app.blob,caller..expression.end);
    let spelling=resolve(p,&key("name",name))?;
    let namespace=resolve(p,&key("namespace","value"))?;
    for (unit,id,role,range) in [(&app,&reference,1u64,reference_span.clone()),(&lib,&decl,0,declaration_span.clone())]{
        semantics.expect("lexical",&[id,&unit.scope,&role.into()],&unit.blob,range.clone());
        semantics.expect("spelling",&[id,&spelling,&namespace],&unit.blob,range);
    }
    semantics.expect("staticMethod",&[&decl],&lib.blob,declaration_span.clone());
    semantics.expect("exported",&[&decl],&lib.blob,0..declaration_span.end);

    let lookup=Lookup{target,reference};
    let input:[u8;32]=Sha256::digest(&encoded).into();
    let mut certificates=Certificates::default();
    certificates.select(lookup.clone(),input);
    let reports=[(Layer::Syntax,syntax),(Layer::Semantics,semantics),(Layer::Dependencies,build)];
    if p.sources.iter().any(|s|!reports.iter().any(|(_,r)|r.version==s.4)){return None}
    for (layer,report) in reports{
        if !certificates.observe(report.evidence(p,layer,&lookup,input)?){return None}
    }
    let ((table,args),_)=certificates.certificate(&lookup)?;
    if args!=[lookup.target,lookup.reference]{return None}
    Some(fact(&table,vec![Id(target_key),Id(reference_key)],reference_span))
}

pub(super) fn check_rejections(p:&Package){
    // Remove both the fact and its provenance. These are still well-formed
    // packages, so rejection must come from the coverage checks.
    let tag=serde_json::to_string(&(Some("api"),b"api.ets".as_slice())).unwrap();
    let unit=resolve(p,&key("unit",&tag)).unwrap();
    let blob=resolve(p,&key("blob",&digest(LIB))).unwrap();
    for table in ["scopeLink","exported","rangeAt","targetUnit","fileIn"]{
        let mut missing=p.clone();
        let removed=one(missing.sources.iter().filter(|s|s.0.0==table &&
            match table{
                "rangeAt"=>s.1==ObjectId::Number(blob.clone()),
                "targetUnit"=>s.0.1[1]==unit,
                "fileIn"=>s.0.1[3]==blob,
                _=>true,
            })).unwrap().0.clone();
        missing.sources.retain(|s|s.0!=removed);
        missing.rows.retain(|r|r!=&removed);
        assert!(Package::parse(&serde_json::to_vec(&missing).unwrap()).is_ok());
        assert!(certify(&missing).is_none(),"accepted missing {table}");
    }
    let mut reversed=p.clone();
    let edge=reversed.sources.iter_mut().find(|s|s.0.0=="scopeLink").unwrap();
    edge.0.1.swap(0,2);
    reversed.rows.iter_mut().find(|r|r.0=="scopeLink").unwrap().1.swap(0,2);
    assert!(certify(&reversed).is_none());
    let mut substituted=p.clone();
    let import=substituted.sources.iter_mut().find(|s|s.0.0=="scopeLink").unwrap();
    import.2=1.into();
    assert!(certify(&substituted).is_none());
}
