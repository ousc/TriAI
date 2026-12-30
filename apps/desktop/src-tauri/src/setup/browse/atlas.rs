//! Local visualization over the same native selection and published snapshot
//! as the reader. No caller-supplied paths, objects or URLs are used as grants.
use super::{
    Bridge, Reply, Session, Tree, authorized_profile, boundary, list, oid, same_root,
    trusted_document,
};
use crate::setup::{Root, directory, mirror, record};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, Mutex},
};
#[cfg(installed_bootstrap)]
use tauri::Manager;
use triai_core::workspace::directories;

#[path = "atlas_inventory.rs"]
mod inventory;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pin {
    name: String,
    branch: String,
    commit: String,
}
#[derive(Serialize, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
struct Link {
    source: String,
    from: String,
    line: usize,
    source_commit: String,
    text: String,
    target: String,
    to: String,
    end_line: usize,
    target_commit: String,
    target_text: String,
    resource: String,
    kind: String,
    status: String,
    count: usize,
}
struct Catalog {
    trees: Vec<Tree>,
    dirs: Vec<Vec<String>>,
    links: Vec<Link>,
    digests: Vec<BTreeMap<String, String>>,
    warnings: Vec<&'static str>,
}
type Cached = Option<(String, Arc<Catalog>)>;
static CACHE: Mutex<Cached> = Mutex::new(None);

fn requested(rows: &[Value], pins: Option<&[Pin]>) -> Reply<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for row in rows {
        let name = row["name"].as_str().ok_or("STALE")?;
        let commit = row["commit"].as_str().filter(|s| oid(s)).ok_or("STALE")?;
        let branch = row["branch"].as_str().ok_or("STALE")?;
        if pins.is_none_or(|p| {
            p.iter()
                .any(|r| r.name == name && r.commit == commit && r.branch == branch)
        }) && !names.insert(name.to_string())
        {
            return Err("AMBIGUOUS");
        }
    }
    if names.is_empty() || pins.is_some_and(|p| p.len() != names.len()) {
        return Err("STALE");
    }
    Ok(names)
}

fn catalog(rows: &[Value], package: Option<&[u8]>) -> Reply<Catalog> {
    let mut trees = vec![];
    let mut dirs = vec![];
    for row in rows {
        let name = row["name"].as_str().ok_or("STALE")?.to_string();
        let commit = row["commit"]
            .as_str()
            .filter(|s| oid(s))
            .ok_or("STALE")?
            .to_string();
        let root = if mirror::source(row)? != *row {
            let root = Root::resolve(Path::new(row["path"].as_str().ok_or("STALE")?))?;
            if !same_root(&root, row) {
                return Err("STALE");
            }
            root
        } else {
            mirror::ensure(&crate::setup::storage::base()?, row)?.0
        };
        let scope = match row.get("includeDirs") {
            None => vec![],
            Some(v) => serde_json::from_value::<Vec<String>>(v.clone()).map_err(|_| "BAD_FRAME")?,
        };
        if !directories::valid(&scope) {
            return Err("FORBIDDEN");
        }
        let mut tree = list(row.clone(), root, name, commit, None)?;
        tree.blobs
            .retain(|path, _| directories::includes(&scope, path.as_bytes()));
        trees.push(tree);
        dirs.push(scope);
    }
    let mut output = Catalog {
        digests: vec![BTreeMap::new(); trees.len()],
        trees,
        dirs,
        links: vec![],
        warnings: vec![],
    };
    if let Some(bytes) = package {
        inventory::project(bytes, &mut output)?;
    } else {
        output.warnings.push("当前版本尚无可读取的知识索引");
    }
    inventory::build_links(&mut output)?;
    output.links.sort();
    output.links.dedup();
    Ok(output)
}
impl Catalog {
    fn answer(
        &self,
        release: &str,
        names: &BTreeSet<String>,
        file: Option<(&str, &str, &str)>,
    ) -> Reply<Value> {
        let mut repos = vec![];
        let mut body = None;
        let mut seen = BTreeSet::new();
        for (i, t) in self.trees.iter().enumerate() {
            if !names.contains(&t.name) {
                continue;
            }
            if !seen.insert(&t.name) {
                return Err("AMBIGUOUS");
            }
            if Root::resolve(&t.root.path)? != t.root {
                return Err("STALE");
            }
            let mut row = json!({"repo":t.name,"branch":t.selection["branch"],"commit":t.commit,"includeDirs":self.dirs[i]});
            #[cfg(installed_bootstrap)]
            if let Some(url) = mirror::origin(&t.selection)?.filter(|s| s.starts_with("https://")) {
                row["web"] = json!(url.trim_end_matches(".git"));
            }
            if let Some((repo, commit, path)) = file {
                if repo == t.name {
                    if commit != t.commit {
                        return Err("STALE");
                    }
                    let id = t.blobs.get(path).ok_or("FORBIDDEN")?;
                    let bytes = t.preview(id)?;
                    if bytes.contains(&0) {
                        return Err("BINARY");
                    }
                    row["digests"] = json!({(path):format!("{:x}",Sha256::digest(&bytes))});
                    body = Some(String::from_utf8(bytes).map_err(|_| "BINARY")?);
                }
            } else {
                row["files"] = json!(t.blobs.keys().collect::<Vec<_>>());
                row["digests"] = json!(self.digests[i]);
            }
            repos.push(row);
        }
        if file.is_some() && body.is_none() {
            return Err("FORBIDDEN");
        }
        let links = self
            .links
            .iter()
            .filter(|e| {
                names.contains(&e.source)
                    && names.contains(&e.target)
                    && file.is_none_or(|(r, c, p)| {
                        (e.source == r && e.from == p && e.source_commit == c)
                            || (e.target == r && e.to == p && e.target_commit == c)
                    })
            })
            .collect::<Vec<_>>();
        let mut result =
            json!({"release":release,"repositories":repos,"links":links,"warnings":self.warnings});
        if let Some(text) = body {
            result["body"] = Value::String(text);
        }
        Ok(result)
    }
}

#[tauri::command]
pub async fn triai_atlas(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    bridge: tauri::State<'_, Arc<Bridge>>,
    pins: Option<Vec<Pin>>,
    repo: Option<String>,
    commit: Option<String>,
    path: Option<String>,
    architecture_repo: Option<String>,
    architecture_commit: Option<String>,
) -> Reply<Value> {
    trusted_document(&webview)?;
    let dir = directory(&webview)?;
    #[cfg(installed_bootstrap)]
    let data = crate::setup::active_data(
        webview
            .app_handle()
            .path()
            .app_data_dir()
            .map_err(|_| "UNAVAILABLE")?,
    );
    let grant = bridge.grant();
    if grant.is_some() {
        boundary::authorize(&webview, &bridge)?;
    }
    let issued = grant.map(|(w, g)| (w.to_owned(), g.to_owned()));
    let handle = session.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let file = match (repo.as_deref(), commit.as_deref(), path.as_deref()) {
            (Some(r), Some(c), Some(p)) if oid(c) && !r.is_empty() && !p.is_empty() => {
                Some((r, c, p))
            }
            (None, None, None) => None,
            _ => return Err("BAD_FRAME"),
        };
        let state = handle.0.lock().map_err(|_| "UNAVAILABLE")?;
        if state.reader_ready && issued.is_none() {
            return Err("FORBIDDEN");
        }
        let published = state.published_only || state.reader_ready;
        let profile = authorized_profile(&state)?.clone();
        let document = state.document.clone();
        drop(state);
        if record::load(&dir)?.as_ref() != Some(&profile) {
            return Err("STALE");
        }
        let rows = profile["repositories"].as_array().ok_or("STALE")?;
        let names = requested(rows, pins.as_deref())?;
        #[cfg(installed_bootstrap)]
        let mut approved = if published {
            super::usages::projected::published::snapshot(
                &data,
                &profile,
                issued.as_ref().map(|v| v.0.as_str()),
            )
        } else {
            None
        };
        #[cfg(installed_bootstrap)]
        let digest = approved.as_ref().map(|s| s.digest.clone());
        #[cfg(not(installed_bootstrap))]
        let digest: Option<String> = None;
        let id = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(&profile, &digest, &issued)).map_err(|_| "STALE")?)
        );
        let release = digest.as_deref().unwrap_or(&id);
        let view = {
            let mut cache = CACHE.lock().map_err(|_| "UNAVAILABLE")?;
            if let Some((_, view)) = cache.as_ref().filter(|(k, _)| k == &id) {
                Arc::clone(view)
            } else {
                #[cfg(installed_bootstrap)]
                let bytes = approved
                    .as_mut()
                    .map(|s| inventory::checked_bytes(&mut s.object, &s.digest))
                    .transpose()?;
                #[cfg(not(installed_bootstrap))]
                let bytes: Option<Vec<u8>> = None;
                let view = Arc::new(catalog(rows, bytes.as_deref())?);
                *cache = Some((id.clone(), Arc::clone(&view)));
                view
            }
        };
        let mut result = view.answer(release, &names, file)?;
        match (architecture_repo, architecture_commit) {
            (None, None) => {}
            (Some(repo), Some(commit)) if file.is_none() && oid(&commit) => {
                if !names.contains(&repo) {
                    return Err("FORBIDDEN");
                }
                let tree = view
                    .trees
                    .iter()
                    .find(|t| t.name == repo && t.commit == commit)
                    .ok_or("STALE")?;
                let mut projection = inventory::architecture(tree)?;
                for key in ["architecture", "texts", "hierarchy"] {
                    result[key] = projection[key].take();
                }
                result["links"]
                    .as_array_mut()
                    .ok_or("BAD_FRAME")?
                    .append(projection["links"].as_array_mut().ok_or("BAD_FRAME")?);
            }
            _ => return Err("BAD_FRAME"),
        }
        #[cfg(installed_bootstrap)]
        if approved
            .as_ref()
            .is_some_and(|s| super::usages::projected::binding(&data).as_ref() != Some(&s.binding))
        {
            return Err("STALE");
        }
        if record::load(&dir)?.as_ref() != Some(&profile) {
            return Err("STALE");
        }
        let state = handle.0.lock().map_err(|_| "UNAVAILABLE")?;
        if published != (state.published_only || state.reader_ready)
            || authorized_profile(&state)? != &profile
            || state.reader_ready && issued.is_none()
        {
            return Err("STALE");
        }
        match (document, state.document.as_ref()) {
            (Some(a), Some(b)) if Arc::ptr_eq(&a, b) => {}
            (None, None) => {}
            _ => return Err("STALE"),
        }
        Ok(result)
    })
    .await
    .map_err(|_| "UNAVAILABLE")??;
    trusted_document(&webview)?;
    if bridge.grant() != grant {
        return Err("STALE");
    }
    if grant.is_some() {
        boundary::authorize(&webview, &bridge)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_grant_required() {
        let commit = "a".repeat(40);
        let rows = [
            json!({"name":"a","branch":"stable","commit":commit}),
            json!({"name":"b","branch":"main","commit":commit}),
        ];
        let mut pin = Pin {
            name: "a".into(),
            branch: "stable".into(),
            commit: commit.clone(),
        };
        assert_eq!(
            requested(&rows, Some(std::slice::from_ref(&pin))).unwrap(),
            BTreeSet::from(["a".to_string()])
        );
        pin.branch = "main".into();
        assert!(requested(&rows, Some(std::slice::from_ref(&pin))).is_err());
        pin.branch = "stable".into();
        pin.commit = "b".repeat(40);
        assert!(requested(&rows, Some(&[pin])).is_err());
        assert!(requested(&[rows[0].clone(), rows[0].clone()], None).is_err());
    }
}
