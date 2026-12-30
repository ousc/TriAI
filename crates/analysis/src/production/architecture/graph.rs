use super::*;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Ord, PartialOrd)]
pub struct Edge {
    pub source: String,
    pub target: String,
    pub kind: String,
    pub status: String,
    pub condition: String,
    pub supports: Vec<usize>,
}
/// One support is conjunctive. Independent rows in a bucket are alternatives.
/// Projection is direct only. No transitive endpoint joins on repository names.
pub fn edges(facts: &[Fact]) -> Vec<Edge> {
    let mut groups = BTreeMap::new();
    for (i, f) in facts.iter().enumerate() {
        if f.target_repo.is_empty() || f.repo == f.target_repo || f.evidence.is_empty() {
            continue;
        }
        let bilateral = [&f.repo, &f.target_repo]
            .iter()
            .all(|r| f.evidence.iter().any(|e| &e.file.repo == *r));
        let status = if !bilateral && f.status == "verified" {
            "unknown"
        } else {
            &f.status
        };
        let k = f.attrs.get("resource_kind").unwrap_or(&f.kind);
        groups
            .entry((&f.repo, &f.target_repo, k, status, &f.condition))
            .or_insert_with(Vec::new)
            .push(i);
    }
    groups
        .into_iter()
        .map(|((a, b, k, s, c), supports)| Edge {
            source: a.clone(),
            target: b.clone(),
            kind: k.clone(),
            status: s.to_owned(),
            condition: c.clone(),
            supports,
        })
        .collect()
}
/// Choose a single proved dependency partition. Candidates and mixed guards
/// can appear in the overlay but never induce a strongly connected component.
pub fn layout(
    names: &BTreeSet<String>,
    edges: &[Edge],
) -> (Vec<Vec<String>>, BTreeMap<String, usize>) {
    let mut g: BTreeMap<_, BTreeSet<_>> =
        names.iter().map(|n| (n.clone(), BTreeSet::new())).collect();
    let mut partitions = BTreeMap::new();
    for e in edges
        .iter()
        .filter(|e| e.status == "verified" && !e.condition.contains("unknown"))
    {
        partitions
            .entry((&e.kind, &e.condition))
            .or_insert_with(Vec::new)
            .push(e);
    }
    if let Some(group) = partitions.into_values().max_by_key(Vec::len) {
        for e in group {
            if names.contains(&e.target) && names.contains(&e.source) {
                g.get_mut(&e.source).unwrap().insert(e.target.clone());
            }
        }
    }
    let mut rev: BTreeMap<_, BTreeSet<_>> =
        names.iter().map(|n| (n.clone(), BTreeSet::new())).collect();
    for (a, bs) in &g {
        for b in bs {
            rev.get_mut(b).unwrap().insert(a.clone());
        }
    }
    fn visit(
        n: &String,
        g: &BTreeMap<String, BTreeSet<String>>,
        seen: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) {
        if seen.insert(n.clone()) {
            for b in &g[n] {
                visit(b, g, seen, order)
            }
            order.push(n.clone())
        }
    }
    let (mut seen, mut order) = (BTreeSet::new(), vec![]);
    for n in names {
        visit(n, &g, &mut seen, &mut order)
    }
    seen.clear();
    let mut parts = vec![];
    for n in order.iter().rev() {
        let mut p = vec![];
        visit(n, &rev, &mut seen, &mut p);
        if !p.is_empty() {
            p.sort();
            parts.push(p)
        }
    }
    let mut levels = BTreeMap::new();
    for p in parts.iter().rev() {
        let d = p
            .iter()
            .flat_map(|n| g[n].iter())
            .filter_map(|m| levels.get(m).map(|d: &usize| d + 1))
            .max()
            .unwrap_or(0);
        for n in p {
            levels.insert(n.clone(), d);
        }
    }
    (parts, levels)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cycle_and_unrelated_guards() {
        let names = ["a", "b", "c", "d"].map(String::from).into_iter().collect();
        let mut e: Vec<_> = [("a", "b"), ("b", "a"), ("b", "c"), ("c", "b"), ("d", "a")]
            .iter()
            .map(|(a, b)| Edge {
                source: a.to_string(),
                target: b.to_string(),
                condition: "p".into(),
                kind: "uses".into(),
                status: "verified".into(),
                supports: vec![1],
            })
            .collect();
        e[3].condition = "!p".into();
        e[4].status = "candidate".into();
        let (p, l) = layout(&names, &e);
        assert_eq!(p.len(), 3);
        assert_eq!((l["a"], l["b"], l["c"], l["d"]), (1, 1, 0, 0))
    }
}
