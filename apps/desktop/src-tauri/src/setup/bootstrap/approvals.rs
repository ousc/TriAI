//! Validation shared by the explicit Linux host and installed private grants.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

type Reply<T> = Result<T, &'static str>;
const DENY: &str = "FORBIDDEN";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Position {
    pub(super) file: String,
    pub(super) entity: String,
    pub(super) honey_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Call {
    pub(super) target: String,
    pub(super) site: String,
    pub(super) callee: String,
    pub(super) honey_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ArchiveSource {
    pub(super) relation:String, pub(super) args:Vec<String>, pub(super) honey_id:String, pub(super) object:String, pub(super) revision:String,
    pub(super) start:String, pub(super) end:String, pub(super) from:String, pub(super) to:String,
}

pub(super) fn archives(rows:&[ArchiveSource],workspace:&str,release:&str)->Reply<()> {
    use sha2::{Digest,Sha256};
    if !(1..=64).contains(&rows.len()) { return Err(DENY); }
    let mut seen=BTreeSet::new();
    for item in rows {
        let count=match item.relation.as_str(){
            "R04"|"R36"=>2,"R38"|"R56"|"R57"|"R64"=>3,"R60"|"R61"|"R81"|"R82"=>4,
            "R62"=>6,"R80"=>7,_=>return Err(DENY),
        };
        if item.args.len()!=count || !item.args.iter().all(|s| decimal(s))
            || !valid_handle(&item.honey_id) || !seen.insert(&item.honey_id)
            || !(3..=512).contains(&item.object.len()) || item.object.chars().any(char::is_control)
            || !(item.object.starts_with("s:") || item.object.strip_prefix("n:").is_some_and(decimal))
            || !decimal(&item.revision) { return Err(DENY); }
        let bound=|s:&str| s.parse::<usize>().ok().filter(|v| v.to_string()==s).ok_or(DENY);
        let (from,start,end,to)=(bound(&item.from)?,bound(&item.start)?,bound(&item.end)?,bound(&item.to)?);
        if from>start || start>=end || end>to || to-from>65536 {return Err(DENY);}
        // Match wire::handle without narrowing decimal IDs to machine words.
        let args=item.args.iter().map(|s|serde_json::from_str::<triai_core::package::Nat>(s))
            .collect::<Result<Vec<_>,_>>().map_err(|_|DENY)?;
        let canonical=serde_json::to_vec(&(workspace,release,&item.relation,args)).map_err(|_|DENY)?;
        if format!("{:x}",Sha256::digest(canonical))!=item.honey_id{return Err(DENY);}
    }
    Ok(())
}

pub(super) fn decimal(id: &str) -> bool {
    (1..=128).contains(&id.len()) && (id == "0" || !id.starts_with('0'))
        && id.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn valid_handle(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn positions(rows: &[Position]) -> Reply<()> {
    if !(1..=64).contains(&rows.len()) { return Err(DENY); }
    let mut pairs = BTreeSet::new();
    let mut handles = BTreeSet::new();
    for row in rows {
        if !decimal(&row.file) || !decimal(&row.entity)
            || !valid_handle(&row.honey_id)
            || !pairs.insert((&row.file, &row.entity)) || !handles.insert(&row.honey_id)
        { return Err(DENY); }
    }
    Ok(())
}

pub(super) fn calls(rows: &[Call]) -> Reply<()> {
    if !(1..=64).contains(&rows.len()) { return Err(DENY); }
    let mut triples = BTreeSet::new();
    let mut handles = BTreeSet::new();
    for row in rows {
        if !decimal(&row.target) || !decimal(&row.site) || !decimal(&row.callee)
            || !valid_handle(&row.honey_id)
            || !triples.insert((&row.target, &row.site, &row.callee)) || !handles.insert(&row.honey_id)
        { return Err(DENY); }
    }
    Ok(())
}

pub(super) fn archive_allowed(entries: &[ArchiveSource], request:&Value, response:Option<(&Value,u64)>) -> bool {
    entries.iter().any(|item|{
        if request["relation"]!=item.relation || request["honey_id"]!=item.honey_id
            || request["args"]!=json!(item.args) {return false;}
        let Some((value,limit))=response else {return true};
        let (Ok(from),Ok(to))=(item.from.parse::<u64>(),item.to.parse::<u64>()) else {return false};
        let Some(offset)=value["offset"].as_str().and_then(|n|n.parse::<u64>().ok()) else {return false};
        let allowed=request["context_pages"].as_u64().unwrap_or(0).min(64)*1024;
        let kind=match item.relation.as_str(){"R04"=>"code","R81"|"R82"=>"runtime",_=>"document"};
        value["object"]==item.object && value["revision"]==item.revision && value["kind"]==kind
            && value["start"]==item.start && value["end"]==item.end && offset>=from && limit<=to
            && item.start.parse::<u64>().is_ok_and(|n|offset>=n.saturating_sub(allowed))
            && item.end.parse::<u64>().is_ok_and(|n|limit<=n.saturating_add(allowed))
            && value["more"]==(offset>from || limit<to)
    })
}
