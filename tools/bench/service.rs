//! Measured path kernel and real local transport over pre-resolved file edges.
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{
    collections::BTreeMap,fs,io::{self,BufRead,Write},path::{Path,PathBuf},
    sync::{Arc,RwLock},thread,time::Instant,
};
use triai_core::paths::Paths;
use triai_daemon::{instance::Instance,protocol::{Error,Request,Response},transport::accept};

type File=(usize,Vec<(u32,u32)>,String);
struct Graph {forward:Paths<u32>, reverse:Paths<u32>}
impl Graph {
    fn build(files:&[File])->Self {
        let forward:Paths<_>=files.iter().flat_map(|(_,edges,_)|edges.iter().copied()).collect();
        let reverse=forward.reversed();
        Self{forward,reverse}
    }
}
struct Snapshot {
    release:String,
    fingerprint:String,
    files:Vec<File>,
    graph:Option<Graph>,
    prime_ns:Option<u128>,
}

impl Snapshot {
    fn new(root:&Path, previous:Option<&Self>, revision:usize,cold:bool)->Self {
        let files=if let Some(base)=previous {
            let mut files=base.files.clone();
            let patch:Vec<File>=serde_json::from_slice(&fs::read(root.join(revision.to_string())).unwrap()).unwrap();
            assert_eq!(patch.len(),100);
            for item in patch {
                let i=item.0;
                files[i]=item;
            }
            files
        } else {
            (0..10_000).map(|i|{
                let item:File=serde_json::from_slice(&fs::read(root.join("files").join(i.to_string())).unwrap()).unwrap();
                assert_eq!(item.0,i);
                item
            }).collect()
        };
        let fingerprint=format!("{:x}",Sha256::digest(serde_json::to_vec(&files).unwrap()));
        let start=Instant::now();
        let graph=(!cold).then(||Graph::build(&files));
        let prime_ns=graph.as_ref().map(|_|start.elapsed().as_nanos());
        Self{release:revision.to_string(),fingerprint,files,graph,prime_ns}
    }

    fn page(&self,args:&Value)->Result<(Value,u128,u128),Error> {
        let symbol=args["symbol"].as_str().and_then(|v|v.parse::<u32>().ok()).ok_or(Error::BadQuery)?;
        let start=Instant::now();
        let temp=self.graph.is_none().then(||Graph::build(&self.files));
        let graph=self.graph.as_ref().or(temp.as_ref()).ok_or(Error::Internal)?;
        let incoming=args["direction"]=="incoming";
        let path=if incoming {&graph.reverse} else {&graph.forward};
        let scan=start.elapsed().as_nanos();
        let start=Instant::now();
        let direct=args["scope"]=="direct";
        let values:Vec<_>=if direct {
            path.successors(&symbol).copied().collect()
        } else {
            path.reachable(&symbol).into_iter().collect()
        };
        let prefix=format!("{}:{symbol}:{incoming}:{direct}:",self.release);
        let offset=match args.get("cursor") {
            Some(cursor)=>cursor.as_str().and_then(|c|c.strip_prefix(&prefix)).and_then(|v|v.parse::<usize>().ok()).ok_or(Error::BadCursor)?,
            None=>0
        };
        if offset>values.len(){return Err(Error::BadCursor);}
        let end=(offset+100).min(values.len());
        let next=(end<values.len()).then(||format!("{prefix}{end}"));
        let solve=start.elapsed().as_nanos();
        // No shared derived graph survives a cold page. Drop both adjacency
        // maps before acknowledging completion, not on the next request.
        let discard=Instant::now();
        let cold=temp.is_some();
        drop(temp);
        let discard_ns=if cold {discard.elapsed().as_nanos()} else {0};
        let mut items=Vec::new();
        for &v in &values[offset..end] {
            let (caller,callee)=if incoming {(v,symbol)} else {(symbol,v)};
            let mut row=json!({"caller":caller.to_string(),"callee":callee.to_string(),
                "honey_id":format!("{}:{}:{caller}:{callee}",self.release,self.fingerprint)});
            if direct {
                let site=if incoming {caller%10000} else {callee%10000};
                row["site"]=json!(site.to_string());
            }
            items.push(row);
        }
        let mut result=json!({"workspace":args["workspace"],"release":self.release,"items":items,
            "coverage":"complete","next_cursor":next});
        if args["bench_cache"]==true {
            result["cache"]=json!({"scope":["forward","reverse"],"hit":!cold,
                "discarded":cold,"prime_ns":self.prime_ns,"discard_ns":discard_ns,
                "lookup_ns":scan,"solve_ns":solve,"snapshot":self.fingerprint});
        }
        Ok((result,scan+discard_ns,solve))
    }
}

type State=Arc<RwLock<BTreeMap<String,Arc<Snapshot>>>>;
fn serve(state:&State,req:Request)->Response {
    let failure=|error|Response::Failure{id:req.id.clone(),error};
    if req.op!="calls"{return failure(Error::BadQuery);}
    let Some(key)=req.args["release"].as_str() else {return failure(Error::BadQuery)};
    let Some(snapshot)=state.read().unwrap().get(key).cloned() else {return failure(Error::IndexNotReady)};
    match snapshot.page(&req.args) {
        Ok((result,scan,solve))=>{
            eprintln!("{}",json!([req.args["workspace"],scan,solve]));
            Response::Success{id:req.id,result}
        }
        Err(e)=>failure(e)
    }
}

pub fn run() {
    let mut args=std::env::args().skip(1);
    let root=PathBuf::from(args.next().unwrap());
    let endpoint=Instance::acquire(args.next().unwrap()).unwrap();
    let cold=args.next().as_deref()==Some("cold");
    let mut current=Arc::new(Snapshot::new(&root,None,0,cold));
    let state:State=Arc::new(RwLock::new(BTreeMap::from([("0".into(),current.clone())])));
    let shared=state.clone();
    thread::spawn(move||loop {
        let Ok(peer)=endpoint.accept() else {break};
        let state=shared.clone();
        thread::spawn(move|| {
            let socket=peer.into_stream();
            let Ok(reader)=socket.try_clone() else {return};
            if let Ok((mut input,mut output))=accept(reader,socket,true,|_|{}) {
                while let Ok(request)=input.receive(){
                    if output.respond(&serve(&state,request)).is_err(){break;}
                }
            }
        });
    });
    println!("0");
    io::stdout().flush().unwrap();
    for line in io::stdin().lock().lines() {
        let rev=line.unwrap().parse::<usize>().unwrap();
        assert_eq!(state.read().unwrap().len(),rev);
        current=Arc::new(Snapshot::new(&root,Some(&current),rev,cold));
        state.write().unwrap().insert(current.release.clone(),current.clone());
        println!("{rev}");
        io::stdout().flush().unwrap();
    }
}
