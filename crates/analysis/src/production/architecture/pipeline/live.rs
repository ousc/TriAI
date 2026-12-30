//! A repository-scoped projection of the same immutable inputs as --atlas.
//! Callers bind paths to Git blobs before scanning; no filesystem access here.
use super::*;
use serde_json::Value;

pub struct Live {
    repo: String,
    commit: String,
    available: BTreeSet<(String, String)>,
    anchors: BTreeSet<String>,
    collector: collector::Collector,
    imports: examples::Catalog,
    texts: BTreeMap<String, String>,
}
const CONFIG: &str = "source-only; build flags, platform and applicability unconfirmed";
fn context(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    (!path.contains('/')
        && (lower.starts_with("readme")
            || lower.starts_with("build.")
            || matches!(
                path,
                "CMakeLists.txt"
                    | "Cargo.toml"
                    | "cjpm.toml"
                    | "Makefile"
                    | "bundle.json"
                    | "BUILD.gn"
                    | "package.json"
                    | ".pre-commit-hooks.yaml"
            )))
        || (matches!(lower.split('/').next(), Some("doc" | "docs" | "doc_en"))
            && (lower.ends_with(".md") || lower.ends_with(".rst")))
}
impl Live {
    pub fn new(repo: &str, commit: &str, files: impl Iterator<Item = String>) -> Self {
        let mut slots = BTreeMap::new();
        let mut available = BTreeSet::new();
        for path in files {
            available.insert((repo.to_owned(), path.clone()));
            let lower = path.to_ascii_lowercase();
            let parts = lower.split('/').collect::<Vec<_>>();
            if parts.iter().any(|s| {
                s.starts_with('.')
                    || matches!(
                        *s,
                        "tests"
                            | "test"
                            | "unittests"
                            | "testdata"
                            | "testsuites"
                            | "benchmarks"
                            | "fixtures"
                            | "samples"
                            | "examples"
                            | "mocks"
                            | "vendor"
                            | "third_party"
                            | "node_modules"
                    )
            }) {
                continue;
            }
            let leaf = *parts.last().unwrap();
            let stem = leaf.split('.').next().unwrap();
            let ext = leaf.rsplit('.').next().unwrap();
            let kind = match leaf {
                "bundle.json" | "cjpm.toml" | "cargo.toml" | "package.json" | "cmakelists.txt"
                | "build.gn" | "oh-package.json5" | "module.json5" | "build.gradle"
                | "build.gradle.kts" | "go.mod" | "pyproject.toml" => leaf,
                _ if leaf.ends_with(".d.ts") => "declarations",
                _ if matches!(ext, "h" | "hpp")
                    && parts.iter().any(|s| {
                        matches!(
                            *s,
                            "include" | "api" | "interfaces" | "public" | "innerkits" | "sdk"
                        )
                    }) =>
                {
                    "public-header"
                }
                _ if matches!(
                    ext,
                    "h" | "hpp"
                        | "c"
                        | "cc"
                        | "cpp"
                        | "cxx"
                        | "cj"
                        | "ets"
                        | "java"
                        | "go"
                        | "kt"
                        | "rs"
                        | "cs"
                        | "py"
                        | "js"
                        | "ts"
                        | "swift"
                        | "proto"
                        | "idl"
                        | "aidl"
                        | "ll"
                ) =>
                {
                    ext
                }
                _ => continue,
            };
            let key = (
                if parts.len() > 1 { parts[0] } else { "" }.to_owned(),
                kind.to_owned(),
            );
            let rank = (
                !matches!(stem, "main" | "index" | "mod" | "lib" | "init" | "api"),
                !parts
                    .iter()
                    .any(|s| matches!(*s, "src" | "lib" | "include" | "interfaces" | "api")),
                parts.len(),
                path,
            );
            if slots.get(&key).is_none_or(|prev| prev > &rank) {
                slots.insert(key, rank);
            }
        }
        Self {
            repo: repo.into(),
            commit: commit.into(),
            available,
            anchors: slots.into_values().map(|r| r.3).collect(),
            collector: Default::default(),
            imports: Default::default(),
            texts: BTreeMap::new(),
        }
    }
    pub fn wants(&self, path: &str) -> bool {
        collector::Collector::wants(path) || context(path) || self.anchors.contains(path)
    }
    pub fn scan(&mut self, path: &str, text: &str) -> Result<()> {
        let keep = self.index(path, text)?;
        if keep {
            self.texts.insert(path.to_owned(), text.to_owned());
        }
        Ok(())
    }
    pub fn index(&mut self, path: &str, text: &str) -> Result<bool> {
        let file = File {
            repo: self.repo.clone(),
            commit: self.commit.clone(),
            config: CONFIG.into(),
            path: path.into(),
        };
        if !self
            .available
            .contains(&(file.repo.clone(), file.path.clone()))
        {
            return Err(invalid("unlisted source"));
        }
        let declaration = collector::Collector::wants(path) && self.collector.scan(&file, text);
        if path.ends_with(".cj") {
            self.imports
                .code(&file, &text.lines().collect::<Vec<_>>(), 0, false)
        }
        Ok(declaration || path.ends_with(".cj") || context(path) || self.anchors.contains(path))
    }
    pub fn finish(mut self) -> Result<Value> {
        let mut texts = std::mem::take(&mut self.texts);
        self.project(move |paths| {
            Ok(paths
                .into_iter()
                .filter_map(|p| texts.remove(&p).map(|s| (p, s)))
                .collect())
        })
    }
    pub fn project(
        mut self,
        read: impl FnOnce(BTreeSet<String>) -> Result<BTreeMap<String, String>>,
    ) -> Result<Value> {
        let mut dirs = std::mem::take(&mut self.collector.dirs);
        dirs.sort();
        dirs.dedup();
        let mut facts = self.collector.finish(&self.available)?;
        let mut fallback = BTreeMap::new();
        let mut packages = BTreeMap::<String, Vec<BTreeSet<String>>>::new();
        let mut wanted = self.anchors;
        if !facts.iter().any(|f| f.kind == "component") {
            for (_, p) in &self.available {
                if !p.starts_with('.') {
                    fallback
                        .entry(p.split_once('/').map_or("", |x| x.0).to_owned())
                        .or_insert_with(|| p.clone());
                }
            }
        }
        for f in &facts {
            if f.kind == "component"
                && f.status == "declared"
                && f.attrs.get("kind").is_some_and(|s| s == "package")
            {
                let members =
                    serde_json::from_str(f.attrs.get("members").map_or("[]", String::as_str))?;
                packages.entry(f.object.clone()).or_default().push(members);
            }
        }
        let pin = json!({"repo":self.repo,"commit":self.commit,"config":CONFIG});
        let rules = digest(&(
            "live-ar02/1",
            include_str!("live.rs"),
            include_str!("collector.rs"),
            include_str!("hierarchy.rs"),
            include_str!("examples.rs"),
            include_str!("../components.rs"),
            include_str!("../manifests.rs"),
        ));
        let revision = digest(&(&rules, &pin, &facts, &fallback));
        let row = hierarchy::derive(&self.repo, &pin, &rules, &facts, &fallback, revision)?;
        facts.extend(dirs);
        wanted.extend(
            facts
                .iter()
                .flat_map(|f| f.evidence.iter().map(|e| e.file.path.clone())),
        );
        let (mut links, _) = self.imports.resolve_scope(true);
        for e in &mut links {
            let package = e["resource"]
                .as_str()
                .and_then(|s| s.split_once(" · "))
                .and_then(|(_, p)| p.rsplit_once('.'))
                .map_or("", |x| x.0);
            if !matches!(packages.get(package).map(Vec::as_slice),Some([members]) if members.contains(e["to"].as_str().unwrap_or("")))
            {
                e["status"] = json!("candidate");
            }
            e["relation"] = json!("导入声明");
            for key in ["from", "to"] {
                wanted.insert(e[key].as_str().unwrap().to_owned());
            }
        }
        links.sort_by_cached_key(Value::to_string);
        wanted.extend(
            self.available
                .into_iter()
                .map(|x| x.1)
                .filter(|p| context(p)),
        );
        let texts = read(wanted)?
            .into_iter()
            .map(|(p, s)| {
                (
                    format!("{}/{}/{p}", self.repo, self.commit),
                    Value::String(s),
                )
            })
            .collect();
        let mut result = json!({"architecture":facts,"hierarchy":[row],"links":links});
        result["texts"] = Value::Object(texts);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn make() -> Live {
        Live::new(
            "demo",
            &"a".repeat(40),
            [
                "src/a.cj",
                "lib/b.cj",
                "README.md",
                "CMakeLists.txt",
                "lib/CMakeLists.txt",
            ]
            .map(String::from)
            .into_iter(),
        )
    }
    #[test]
    fn streaming_and_preloaded_have_identical_evidence() {
        let mut buffered = make();
        let mut streamed = make();
        let files = [
            ("src/a.cj", "package client\nimport server.*\n"),
            ("lib/b.cj", "package server\npublic func run() {}\n"),
            ("README.md", "# Demo"),
            ("CMakeLists.txt", "add_subdirectory(lib)\n"),
            ("lib/CMakeLists.txt", "add_library(core STATIC a.cc)\n"),
        ];
        for (path, text) in files {
            assert!(buffered.wants(path));
            buffered.scan(path, text).unwrap();
            streamed.index(path, text).unwrap();
        }
        let result = buffered.finish().unwrap();
        assert_eq!(
            result,
            streamed
                .project(|wanted| Ok(files
                    .into_iter()
                    .filter(|(p, _)| wanted.contains(*p))
                    .map(|(p, v)| (p.to_string(), v.to_string()))
                    .collect()))
                .unwrap()
        );
        assert_eq!(result["hierarchy"][0]["commit"], "a".repeat(40));
        assert_eq!(result["links"][0]["status"], "verified");
        let facts = result["architecture"].as_array().unwrap();
        assert!(facts.iter().any(|f| f["kind"] == "subdirectory"));
        for f in facts {
            for e in f["evidence"].as_array().unwrap() {
                let key = format!(
                    "demo/{}/{}",
                    "a".repeat(40),
                    e["file"]["path"].as_str().unwrap()
                );
                assert!(
                    result["texts"][key]
                        .as_str()
                        .unwrap()
                        .contains(e["text"].as_str().unwrap())
                );
            }
        }
    }
    #[test]
    fn scope_cannot_be_extended_by_an_unlisted_path() {
        let mut live = make();
        assert!(live.scan("secret.cj", "package secret").is_err());
        assert_eq!(live.finish().unwrap()["texts"], json!({}));
    }
}
