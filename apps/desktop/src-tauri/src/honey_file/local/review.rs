//! Read-only enrichment of successful private queue pages. A release package
//! never grants queue access. Do not project rows supplied by the WebView.
use super::{BUDGET,Deserialize,Nat,Package,PathBuf,Sha256,Digest,Value,hex,input,json,package,stamp};
use std::{collections::{BTreeMap,BTreeSet},io::Read,os::unix::fs::MetadataExt,path::Path,sync::Mutex};
use triai_core::{interpreter::Evaluator,package::{Row,Source},plan::Plan};
use triai_daemon::{protocol::{Request,Response},review::{Decision,Proposal}};
mod history;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeGrant {
    workspace:String,release:String,revision:String,package_sha256:String,
    packages:Vec<PathBuf>,bindings:Vec<Binding>,certificates:Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    proposal:String,snapshot:String,original:Option<Excerpt>,proposed:Option<Excerpt>,
    #[serde(default)]
    decision:bool,
    #[serde(default)]
    history:Vec<history::Anchor>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Excerpt {start:usize,end:usize,sha256:String}
impl Excerpt {
    fn text<'a>(&self,data:&'a [u8])->Option<&'a str>{
        let bytes=data.get(self.start..self.end)?;
        if bytes.is_empty()||bytes.len()>16384||digest(bytes)!=self.sha256{return None;}
        let text=std::str::from_utf8(bytes).ok()?;
        (!text.chars().any(|c|c.is_control()&&!matches!(c,'\t'|'\n'|'\r'))).then_some(text)
    }
}
#[derive(Deserialize)]
struct Permit {
    workspace:String,release:String,revision:String,digest:String,reviewer:Option<String>,
    #[serde(default)]
    withdrawals:BTreeMap<String,String>,
}
fn permit_stamp(path:&Path)->Option<(Vec<u8>,u64,u64,i64,i64)>{
    let (file,size)=input(path,65536,true).ok()?;
    let meta=file.metadata().ok()?;
    if meta.mode()&0o7777!=0o600{return None;}
    let mut bytes=Vec::with_capacity(size);
    file.take(size as u64+1).read_to_end(&mut bytes).ok()?;
    if bytes.len()!=size{return None;}
    Some((bytes,meta.dev(),meta.ino(),meta.ctime(),meta.ctime_nsec()))
}
#[derive(Deserialize)]
struct Seen {
    proposal:String,revision:String,task:String,fragment:String,claim:String,item:String,
    status:String,writable:bool,withdrawal:Option<String>,
}
struct Flow {workspace:String,release:String,cursor:Option<String>,rows:Vec<Seen>}

// The native management client serializes requests, with one session per
// window. Forget partial pages on restart, cursor discontinuity or a vote.
static FLOW:Mutex<Option<Flow>>=Mutex::new(None);
pub(crate) fn annotate(request:&Request,mut reply:Response)->Response {
    if matches!(request.op.as_str(),"review_queue"|"review_decide")
        && std::env::var_os("TRIAI_REVIEW_HOST").is_some() {
        let _=append(request,&mut reply);
    }
    reply
}

fn append(request:&Request,reply:&mut Response)->Option<()>{
    let mut pending=FLOW.lock().ok()?;
    let old=pending.take();
    if request.op!="review_queue"{return None;}
    let Response::Success{result,..}=reply else{return None};
    let workspace=request.args["workspace"].as_str()?;
    let release=request.args["release"].as_str()?;
    if result["release"]!=release{return None;}
    let mut flow=if let Some(cursor)=request.args.get("cursor"){
        let prior=old?;
        if prior.workspace!=workspace||prior.release!=release||prior.cursor.as_deref()!=Some(cursor.as_str()?){return None;}
        prior
    }else{Flow{workspace:workspace.into(),release:release.into(),cursor:None,rows:Vec::new()}};
    flow.cursor=result["next_cursor"].as_str().map(str::to_owned);
    let rows=result["candidates"].as_array_mut()?;
    for raw in rows.iter(){
        if flow.rows.len()>=256{return None;}
        flow.rows.push(serde_json::from_str(raw.as_str()?).ok()?);
    }
    if flow.cursor.is_some(){*pending=Some(flow);return None;}
    drop(pending);
    let tail=rows.last_mut()?;
    let mut item:Value=serde_json::from_str(tail.as_str()?).ok()?;
    // Preserve the v1 envelope; the optional attachment belongs to the final
    // page and is discarded on refresh, cancellation and release changes.
    let scopes=project(&flow)?;
    if scopes.is_empty(){return None;}
    item["scopes"]=Value::String(serde_json::to_string(&scopes).ok()?);
    *tail=Value::String(item.to_string());
    Some(())
}

fn nat(s:&str)->Option<Nat>{
    if s.len()>128{return None;}
    let value:Nat=serde_json::from_str(s).ok()?;
    (value.to_string()==s).then_some(value)
}
fn digest(data:&[u8])->String{format!("{:x}",Sha256::digest(data))}
// History already checked object consistency and source bounds. Only use
// unambiguous whole records to reconstruct content-addressed identities.
type Origins<'a>=BTreeMap<&'a Row,Option<(&'a Source,&'a [u8])>>;
fn origins(p:&Package)->Origins<'_>{
    let objects:BTreeMap<_,_>=p.objects.iter().map(|(id,b)|(id,b.as_slice())).collect();
    let mut found=Origins::new();
    for s in &p.sources{
        if !matches!(s.0.0.as_str(),"taskInput"|"candidateItem"|"candidateAt"|
            "completeCandidates"|"finished"){continue;}
        let bytes=objects.get(&s.1).copied().filter(|b|!b.is_empty()&&s.2==Nat::from(0)&&
            s.3==Nat::from(b.len() as u64));
        found.entry(&s.0).and_modify(|entry|*entry=None).or_insert(bytes.map(|b|(s,b)));
    }
    found
}
fn full<'a>(origins:&Origins<'a>,fact:&Row)->Option<(&'a Source,&'a [u8])>{
    origins.get(fact).copied().flatten()
}
type Key=[Nat;3];
struct Member {id:String,item:Nat,task:Nat,detail:Option<String>}

// A preview is not a receipt. The UI must verify the returned job and read
// back the queue. No reviewer identity or decision bytes leave the host.
fn preview(permit:&Permit,id:&str,accept:bool)->Option<(String,String)>{
    let reviewer=permit.reviewer.as_ref()?;
    let original=serde_json::to_vec(&("review-decision/1",&permit.workspace,&permit.release,
        &permit.revision,reviewer,id,accept)).ok()?;
    let decision=Decision{proposal:id.into(),reviewer:reviewer.clone(),object:digest(&original),accept};
    let job=serde_json::to_vec(&("review-rebuild/1",&permit.workspace,&permit.release,&permit.revision,&decision)).ok()?;
    Some((decision.object,digest(&job)))
}

fn bind(package:&Package,p:&Origins<'_>,flow:&Flow,row:&Seen,grant:&Binding,permit:&Permit,
    remaining:&mut usize)->Option<(Key,Member)>{
    let snap=nat(&grant.snapshot)?;
    let task=nat(&row.task)?;
    let fragment=nat(&row.fragment)?;
    let claim=nat(&row.claim)?;
    let item=nat(&row.item)?;
    let (_,input)=full(p,&("taskInput".into(),vec![task.clone(),fragment.clone()]))?;
    let (response,bytes)=full(p,&("candidateItem".into(),vec![task.clone(),item.clone(),claim.clone()]))?;
    let (frozen,_)=full(p,&("candidateAt".into(),vec![snap.clone(),fragment.clone(),claim.clone(),item.clone()]))?;
    if response.1!=frozen.1||response.4!=frozen.4{return None;}
    // The previous snapshot belongs to the archived publication. Never
    // infer it from the grant's current snapshot or accept it from JS.
    if permit.withdrawals.get(&row.proposal)!=row.withdrawal.as_ref()
        || row.writable&&(row.status!="pending"||permit.reviewer.is_none()){return None;}
    if let Some(previous)=&row.withdrawal{
        let prior=nat(previous)?;
        if package.rows.binary_search(&("published".into(),vec![prior.clone(),item.clone()])).is_err(){
            return None;
        }
        let (old,_)=full(p,&("candidateAt".into(),vec![prior,fragment.clone(),claim.clone(),item.clone()]))?;
        if old.1!=response.1||old.4!=response.4{return None;}
    }
    // Match the persistent review-proposal/1 identity including BOTH archived
    // objects. Same-number items in a different task or revision cannot join.
    let proposal=Proposal{revision:row.revision.clone(),task:row.task.clone(),fragment:row.fragment.clone(),
        claim:row.claim.clone(),item:row.item.clone(),input_object:digest(input),response_object:digest(bytes)};
    let canonical=serde_json::to_vec(&("review-proposal/1",&flow.workspace,&flow.release,&proposal)).ok()?;
    if digest(&canonical)!=row.proposal{return None;}
    let detail=(||{
        // The two byte ranges need their own authorizations. Never return an
        // entire task record just because its hash matched the queue.
        let original=grant.original.as_ref()?.text(input)?;
        let proposed=grant.proposed.as_ref()?.text(bytes)?;
        let previews=if row.writable&&grant.decision{
            Some(if let Some(previous)=&row.withdrawal{
                // A single pair denotes a withdrawal. A vote always has two
                // previews. There is no synthetic accept/reject decision.
                let bytes=serde_json::to_vec(&("review-withdraw/1",&permit.workspace,&permit.release,
                    &permit.revision,permit.reviewer.as_ref()?,&row.proposal,previous)).ok()?;
                vec![(previous.clone(),digest(&bytes))]
            }else{
                vec![preview(permit,&row.proposal,true)?,preview(permit,&row.proposal,false)?]
            })
        }else{None};
        let text=serde_json::to_string(&(original,proposed,previews)).ok()?;
        *remaining=remaining.checked_sub(serde_json::to_string(&text).ok()?.len())?;
        Some(text)
    })();
    Some(([snap,fragment,claim],Member{id:row.proposal.clone(),item,task,detail}))
}

fn certificate(p:&Package,origins:&Origins<'_>,key:&Key,members:&[Member],approved:&[String])->Option<String>{
    let (source,raw)=full(origins,&("completeCandidates".into(),key.to_vec()))?;
    let id=digest(raw);
    if !approved.contains(&id){return None;}
    // Reconstruct the producer's canonical completeCandidates/1 manifest.
    // Independently pinned bytes are insufficient if the task ledger changed.
    let [snap,frag,claim]=key;
    let current:BTreeSet<_>=p.rows.iter().filter_map(|(name,args)|match args.as_slice(){
        [s,t] if s==snap&&matches!(name.as_str(),"finished"|"pending"|"failedTask")=>Some(t),
        _=>None,
    }).collect();
    let tasks:BTreeSet<_>=p.rows.iter().filter_map(|(name,args)|match args.as_slice(){
        [t,f] if name=="taskInput"&&f==frag&&current.contains(t)=>Some(t),
        _=>None,
    }).collect();
    if tasks.is_empty()||members.iter().any(|member|!tasks.contains(&member.task)){return None;}
    let mut records=BTreeSet::new();
    let mut remaining=raw.len();
    let mut seen=BTreeSet::new();
    for row @ (name,args) in &p.rows{
        match (name.as_str(),args.as_slice()){
            ("taskInput",[t,f]) if tasks.contains(t)=>if f!=frag{return None;},
            ("candidateItem",[t,i,c]) if tasks.contains(t)=>{
                if c==claim&&(!seen.insert(i)||!members.iter().any(|m|m.item==*i&&m.task==*t)){return None;}
            }
            ("finished",[s,t]) if s==snap&&tasks.contains(t)=>{}
            ("pending"|"failedTask",[s,t]) if s==snap&&tasks.contains(t)=>return None,
            _=>continue,
        }
        let record=full(origins,row)?;
        remaining=remaining.checked_sub(record.1.len())?;
        records.insert(record);
    }
    if seen.len()!=members.len(){return None;}
    let mut hash=Sha256::new();
    serde_json::to_writer(&mut hash,&("completeCandidates/1",&p.release,&source.4,key,tasks,records)).ok()?;
    if format!("{:x}",hash.finalize())!=id{return None;}
    Some(id)
}

fn project(flow:&Flow)->Option<Vec<Value>>{
    let raw=std::env::var("TRIAI_REVIEW_HOST").ok()?;
    if raw.len()>65536||!raw.trim_start().starts_with('{'){return None;}
    let config:ScopeGrant=serde_json::from_str(&raw).ok()?;
    if config.workspace!=flow.workspace||config.release!=flow.release||config.bindings.len()>256
        ||config.certificates.len()>256||config.certificates.iter().any(|c|!hex(c))
        ||flow.rows.iter().any(|r|r.revision!=config.revision){return None;}
    let mut bindings=BTreeMap::new();
    for b in config.bindings{
        if !hex(&b.proposal)||bindings.insert(b.proposal.clone(),b).is_some(){return None;}
    }
    let root=PathBuf::from(std::env::var_os("TRIAI_STORE")?);
    let policy=root.join("policy.json");
    let review=root.join("reviews.json");
    let original=permit_stamp(&review)?;
    let permit:Permit=serde_json::from_slice(&original.0).ok()?;
    if permit.workspace!=flow.workspace||permit.release!=flow.release||permit.revision!=config.revision
        ||permit.digest!=config.package_sha256
        ||permit.withdrawals.iter().any(|(id,previous)|!hex(id)||nat(previous).is_none()){return None;}
    let active=||stamp(&policy,&flow.workspace,&flow.release,&permit.digest);
    let initial=active().ok()?;
    let package=package(&config.packages,&flow.release,&permit.digest,&||Ok(())).ok()?;
    let origins=origins(&package);
    let plan=Plan::embedded().ok()?;
    let evaluator=Evaluator::new(&plan,&package.ids,&package.rows,BUDGET).ok()?;
    let mut groups=BTreeMap::<Key,Vec<Member>>::new();
    let mut remaining=128*1024;
    for row in &flow.rows{
        let Some(grant)=bindings.get(&row.proposal) else{continue};
        if let Some((key,member))=bind(&package,&origins,flow,row,grant,&permit,&mut remaining){
            groups.entry(key).or_default().push(member);
        }
    }
    let mut scopes=Vec::new();
    let mut history_budget=65536usize;
    for (key,members) in groups{
        let [snap,frag,claim]=&key;
        let frozen:BTreeSet<_>=package.rows.iter().filter_map(|(name,fields)|
            (name=="candidateAt"&&fields.starts_with(&key)).then(||fields.get(3)).flatten()).collect();
        let covered=!members.is_empty()&&frozen.len()==members.len()&&
            frozen==members.iter().map(|m|&m.item).collect::<BTreeSet<_>>();
        let cert=covered.then(||certificate(&package,&origins,&key,&members,&config.certificates)).flatten();
        let mut applicable=None;
        let mut has_doc=false;
        let mut unknown=false;
        for (name,fields) in &package.rows{
            if name!="rangeAtDoc"||fields.first()!=Some(frag){continue;}
            has_doc=true;
            let doc=fields.get(1)?;
            if evaluator.member("R55",&[doc.clone(),snap.clone(),Nat::from(1)]).ok()?{
                applicable=Some(true);break;
            }
            unknown|=!evaluator.member("R55",&[doc.clone(),snap.clone(),Nat::from(0)]).ok()?;
        }
        if applicable.is_none()&&has_doc&&!unknown{applicable=Some(false);}
        let excluded=covered&&applicable==Some(true)&&cert.is_some()&&evaluator.member("R69",&key).ok()?;
        for member in members{
            let rejected=evaluator.member("R68",&[snap.clone(),member.item.clone(),claim.clone()]).ok()?;
            let history=history::project(&package,&evaluator,&origins,&key,&member,
                &bindings.get(&member.id)?.history,&mut history_budget);
            scopes.push(json!({"proposal":member.id,"snapshot":snap.to_string(),"certificate":cert,
                "covered":covered,"applicable":applicable,"r68":rejected,"r69":excluded,
                "detail":member.detail,"history":history}));
        }
    }
    if active().ok()?!=initial||permit_stamp(&review)?!=original{return None;}
    Some(scopes)
}
