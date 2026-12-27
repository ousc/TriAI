//! Linked only into the offline acceptance binary. The second window loads
//! local HTML without any capability. Navigation signals never serve pages.
use crate::{local,origin};
use std::sync::{Arc,atomic::{AtomicU8,Ordering}};
use tauri::{App,AppHandle,Url,WebviewUrl,WebviewWindowBuilder};

const WINDOW:u8=1;
const NAVIGATION:u8=2;
const MAIN:u8=4;
const ALL:u8=WINDOW | NAVIGATION | MAIN;

pub fn script(secondary:bool)->String{
    format!("({})({secondary});",include_str!("offline-smoke.js"))
}

pub struct Probe{
    handle:AppHandle,
    received:AtomicU8,
}

impl Probe{
    pub fn install(app:&App)->tauri::Result<Arc<Self>>{
        let probe=Arc::new(Self{handle:app.handle().clone(),received:AtomicU8::new(0)});
        let secondary=Arc::clone(&probe);
        WebviewWindowBuilder::new(app,"offline-secondary",WebviewUrl::App("index.html".into()))
            .visible(false).focused(false)
            .initialization_script(script(true))
            .on_navigation(move |url|secondary.navigation(true,url))
            .build()?;
        Ok(probe)
    }

    fn mark(&self,flag:u8){
        let previous=self.received.fetch_or(flag,Ordering::AcqRel);
        if previous!=ALL && (previous | flag)==ALL{
            println!("TRIAI_OFFLINE_SOURCE_DENIED");
            println!("TRIAI_OFFLINE_DIRECTORY_DENIED");
            println!("TRIAI_OFFLINE_SETUP_DENIED");
            println!("TRIAI_OFFLINE_PROFILE_DENIED");
            println!("TRIAI_OFFLINE_BUILD_DENIED");
            println!("TRIAI_OFFLINE_OPEN_DENIED");
            println!("TRIAI_OFFLINE_POSITION_DENIED");
            println!("TRIAI_OFFLINE_BOUNDARIES_READY");
            println!("TRIAI_OFFLINE_WEBVIEW_READY");
            self.handle.exit(0);
        }
    }

    pub fn navigation(&self,secondary:bool,url:&Url)->bool{
        if local(url){return true}
        if origin::page(url).local(true) && url.fragment().is_none(){
            match (secondary,url.path()){
                (true,"/__triai_secondary_denied")=>self.mark(WINDOW),
                (false,"/assets/__triai_outside_entry.js")=>self.mark(NAVIGATION),
                (false,_) if origin::probe(url)=>self.mark(MAIN),
                (_,path) if path.starts_with("/__triai_failed_")=>{
                    let stage=match path.trim_start_matches("/__triai_failed_"){
                        s @ ("startup"|"render"|"filesystem"|"shell"|"triai_read"|"triai_cancel"|
                            "triai_repository_sync"|"triai_repository_task"|"triai_repository_source"|
                            "triai_repository_directory"|"triai_publication"|"triai_setup_pick"|"triai_setup_clear"|
                            "triai_setup_save"|"triai_setup_saved"|"triai_setup_build"|
                            "triai_setup_open"|"triai_position_source"|"csp"|"navigation")=>s,
                        _=>"unknown",
                    };
                    eprintln!("TRIAI_OFFLINE_BOUNDARY_FAILED secondary={secondary} stage={stage}");
                    self.handle.exit(1);
                }
                _=>{}
            }
        }
        false
    }
}
