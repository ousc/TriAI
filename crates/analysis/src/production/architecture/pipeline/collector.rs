use super::*;

#[derive(Default)]
pub(super) struct Collector {
    facts: Vec<Fact>,
    members: BTreeMap<String, BTreeSet<String>>,
    scopes: BTreeMap<String, Fact>,
    pub(super) dirs: Vec<Fact>,
}
impl Collector {
    pub(super) fn wants(path: &str) -> bool {
        let leaf = path.rsplit('/').next().unwrap_or_default();
        let manifest = matches!(leaf, "bundle.json" | "BUILD.gn");
        let build = leaf == "CMakeLists.txt" || leaf.ends_with(".cmake");
        manifest
            || build
            || matches!(
                leaf.rsplit('.').next().unwrap_or_default(),
                "cj" | "go"
                    | "java"
                    | "kt"
                    | "scala"
                    | "proto"
                    | "cpp"
                    | "cc"
                    | "cxx"
                    | "h"
                    | "hpp"
                    | "cs"
                    | "rs"
            )
    }
    pub(super) fn scan(&mut self, file: &File, source: &str) -> bool {
        let leaf = file.path.rsplit('/').next().unwrap_or_default();
        let manifest = matches!(leaf, "bundle.json" | "BUILD.gn");
        let build = leaf == "CMakeLists.txt" || leaf.ends_with(".cmake");
        let Self {
            facts,
            members,
            scopes,
            dirs,
        } = self;
        let mut local = vec![];
        if manifest {
            manifests::scan(file, source, &mut local)
        } else {
            components::scan(file, source, &mut local)
        }
        let keep = !local.is_empty();
        for mut fact in local {
            if leaf == "CMakeLists.txt" && fact.kind == "subdirectory" && fact.status == "declared"
            {
                dirs.push(fact);
                continue;
            }
            if fact.kind == "gn-target" {
                fact.attrs.insert("kind".into(), fact.object.clone());
                fact.object = fact.subject.clone();
                fact.subject = format!("gn:{}", fact.id());
                fact.kind = "component".into();
                fact.stage = "AR02".into();
            }
            if fact.stage != "AR02" {
                continue;
            }
            if fact.kind == "member" && !build {
                members
                    .entry(fact.subject.clone())
                    .or_default()
                    .insert(fact.object.clone());
                scopes
                    .entry(fact.subject.clone())
                    .and_modify(|prev| {
                        if fact < *prev {
                            prev.clone_from(&fact)
                        }
                    })
                    .or_insert(fact);
            } else if fact.status == "declared"
                && matches!(
                    fact.kind.as_str(),
                    "component" | "member" | "order" | "link" | "object-input"
                )
            {
                facts.push(fact);
            }
        }

        keep
    }
    pub(super) fn finish(self, available: &BTreeSet<(String, String)>) -> Result<Vec<Fact>> {
        let Self {
            mut facts,
            members,
            scopes,
            ..
        } = self;
        components::resolve(&scopes.into_values().collect::<Vec<_>>(), &mut facts);
        facts.retain(|f| {
            f.kind != "member" || available.contains(&(f.repo.clone(), f.object.clone()))
        });
        for f in &mut facts {
            if f.kind == "component"
                && let Some(paths) = members.get(&f.subject)
            {
                f.attrs
                    .insert("members".into(), serde_json::to_string(paths)?);
            }
        }
        facts.sort();
        facts.dedup();

        Ok(facts)
    }
}
