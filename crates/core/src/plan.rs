//! Validated, offline execution plan for triai/1. Slots in this AST are
//! absolute within a rule invocation. Query-level witness indices are separate.
use crate::package::Nat;
use serde::{Deserialize, Deserializer, de::Error as _};
use std::collections::{BTreeMap, BTreeSet};

const EMBEDDED: &str = include_str!("../../../tools/rules/plan.json");

// A public relation can have no callers at all. Checking call sites alone
// would silently accept a changed public arity or a reordered parameter list.
const SOURCES: [&str; 8] = [
    include_str!("../../../lean/model/A.rules"),
    include_str!("../../../lean/model/B.rules"),
    include_str!("../../../lean/model/C.rules"),
    include_str!("../../../lean/model/D.rules"),
    include_str!("../../../lean/model/E.rules"),
    include_str!("../../../lean/model/F.rules"),
    include_str!("../../../lean/model/G.rules"),
    include_str!("../../../lean/model/H.rules"),
];

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Term {
    Var {
        slot: usize,
    },
    Nat {
        #[serde(deserialize_with = "decimal")]
        value: Nat,
    },
    Add {
        args: Box<[Term; 2]>,
    },
    Mul {
        args: Box<[Term; 2]>,
    },
}

fn decimal<'de, D: Deserializer<'de>>(de: D) -> Result<Nat, D::Error> {
    let s = String::deserialize(de)?;
    if s.is_empty() || (s.len() > 1 && s.starts_with('0')) || !s.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(D::Error::custom("expected canonical natural number"));
    }
    s.parse().map(Nat).map_err(D::Error::custom)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Expr {
    Eq { args: [Term; 2] },
    Lt { args: [Term; 2] },
    Le { args: [Term; 2] },
    Scan { name: String, args: Vec<Term> },
    Call { name: String, args: Vec<Term> },
    And { args: Vec<Expr> },
    Or { args: Vec<Expr> },
    Not { body: Box<Expr> },
    Exists { names: Vec<String>, body: Box<Expr> },
    Special { name: String, inputs: Vec<String> },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub params: Vec<String>,
    pub body: Expr,
    pub reads: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    name: String,
    arity: usize,
    readers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    schema: String,
    tables: Vec<Table>,
    rules: Vec<Rule>,
}

#[derive(Debug, Clone)]
pub struct Plan {
    rules: BTreeMap<String, Rule>,
    pub(crate) embedded_rules: bool,
}

// Special algorithms consume ordered child predicates and possibly raw tables.
// These are execution contracts, not inferred from the plan's own read sets.
struct Special {
    arity: usize,
    inputs: &'static [(&'static str, usize)],
    tables: &'static [&'static str],
}

fn special(name: &str) -> Option<Special> {
    let (arity, inputs, tables): (usize, &[(&str, usize)], &[&str]) = match name {
        "depPath" => (3, &[("depEdge", 3)], &[]),
        "scopePath" => (3, &[("R08", 3)], &[]),
        "ancestorPath" => (3, &[("inherits", 3)], &[]),
        "callPath" => (3, &[("callEdge", 3)], &[]),
        "avoidPath" => (4, &[("avoid", 4)], &[]),
        "controlPath" => (3, &[("R22", 3)], &[]),
        "copyPath" => (3, &[("copies", 3)], &[]),
        "livePath" => (5, &[("liveStep", 5)], &[]),
        "causalPath" => (3, &[("causalEdge", 3)], &[]),
        "typed" => (
            3,
            &[("R13", 3)],
            &[
                "typeVariable",
                "typeDecl",
                "sameType",
                "literalType",
                "renderedType",
            ],
        ),
        "balanced" => (
            3,
            &[("localFlow", 3), ("enterCall", 4), ("leaveCall", 4)],
            &[],
        ),
        "proved" => (2, &[("supports", 3)], &["ruleHead", "premise"]),
        "certificate" => (2, &[("proved", 2)], &[]),
        _ => return None,
    };
    Some(Special {
        arity,
        inputs,
        tables,
    })
}

impl Plan {
    pub fn embedded() -> Result<Self, String> {
        let mut plan = Self::parse(EMBEDDED)?;
        plan.embedded_rules = true;
        Ok(plan)
    }

    /// Check signatures, lexical bindings, the ordered call graph and both
    /// directions of the conservative read sets before allowing evaluation.
    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if doc.format != "triai-plan/1" || doc.schema != "triai/1" {
            return Err("unsupported plan format or schema".into());
        }
        let tables: BTreeMap<_, _> = crate::SIGNATURES
            .lines()
            .map(|line| {
                let (name, args) = line.split_once('(').ok_or("invalid embedded catalog")?;
                Ok::<_, String>((name, args.split(',').count()))
            })
            .collect::<Result<_, _>>()?;
        if tables
            .iter()
            .map(|(&n, &a)| (n, a))
            .ne(doc.tables.iter().map(|t| (t.name.as_str(), t.arity)))
        {
            return Err("table signatures do not match catalog".into());
        }

        let mut signatures = SOURCES
            .into_iter()
            .flat_map(str::lines)
            .filter(|line| !line.trim().is_empty() && !line.starts_with(['#', '+']))
            .map(|line| {
                line.split('|')
                    .next()
                    .unwrap_or_default()
                    .split_whitespace()
            });
        let mut rules = BTreeMap::new();
        let mut readers = BTreeMap::<String, BTreeSet<String>>::new();
        for rule in doc.rules {
            let name = &rule.name;
            if !identifier(name) || tables.contains_key(name.as_str()) || rules.contains_key(name) {
                return Err(format!("invalid or duplicate rule {name}"));
            }
            let signature = signatures.next().ok_or("unexpected extra rule")?;
            if signature.ne(std::iter::once(name)
                .chain(&rule.params)
                .map(String::as_str))
            {
                return Err(format!("signature or order mismatch at {name}"));
            }
            let mut validation = Validation {
                tables: &tables,
                rules: &rules,
                reads: BTreeSet::new(),
            };
            validation
                .validate(&rule)
                .map_err(|e| format!("{name}: {e}"))?;
            if validation.reads.iter().ne(&rule.reads) {
                return Err(format!("read set mismatch for {name}"));
            }
            if name.starts_with('R') {
                for t in &rule.reads {
                    readers.entry(t.clone()).or_default().insert(name.clone());
                }
            }
            rules.insert(name.clone(), rule);
        }
        if signatures.next().is_some()
            || rules.len() != 124
            || rules.keys().filter(|n| n.starts_with('R')).count() != 85
            || !(1..=85).all(|i| rules.contains_key(&format!("R{i:02}")))
            || rules.keys().filter(|n| special(n).is_some()).count() != 13
        {
            return Err("missing or unexpected rule definitions".into());
        }
        for table in doc.tables {
            if readers
                .get(&table.name)
                .into_iter()
                .flatten()
                .ne(&table.readers)
            {
                return Err(format!("reader mismatch for {}", table.name));
            }
        }
        // Custom plans may have identical signatures and different bodies.
        Ok(Self { rules, embedded_rules: false })
    }

    pub fn arity(&self, name: &str) -> Option<usize> {
        self.rule(name)
            .filter(|_| name.starts_with('R'))
            .map(|r| r.params.len())
    }

    pub fn rule(&self, name: &str) -> Option<&Rule> {
        self.rules.get(name)
    }
}

fn identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn bind<'a>(frame: &mut Vec<&'a str>, names: &'a [String]) -> Result<(), String> {
    if names.is_empty() {
        return Err("empty binder".into());
    }
    for name in names {
        if !identifier(name) || frame.contains(&name.as_str()) {
            return Err(format!("invalid or shadowed variable {name}"));
        }
        frame.push(name);
    }
    Ok(())
}

fn terms(args: &[Term], slots: usize) -> Result<(), String> {
    for term in args {
        match term {
            Term::Var { slot } if *slot >= slots => return Err(format!("unbound slot {slot}")),
            Term::Add { args } | Term::Mul { args } => terms(args.as_ref(), slots)?,
            _ => {}
        }
    }
    Ok(())
}

struct Validation<'a> {
    tables: &'a BTreeMap<&'a str, usize>,
    rules: &'a BTreeMap<String, Rule>,
    reads: BTreeSet<String>,
}

impl Validation<'_> {
    fn call(&mut self, name: &str, arity: usize) -> Result<(), String> {
        let rule = self
            .rules
            .get(name)
            .ok_or_else(|| format!("unknown or forward call {name}"))?;
        if rule.params.len() != arity {
            return Err(format!("bad arity for {name}"));
        }
        self.reads.extend(rule.reads.iter().cloned());
        Ok(())
    }

    fn validate(&mut self, rule: &Rule) -> Result<(), String> {
        let mut frame = Vec::new();
        bind(&mut frame, &rule.params)?;
        if let Some(contract) = special(&rule.name) {
            let Expr::Special { name, inputs } = &rule.body else {
                return Err("expected special operator".into());
            };
            if name != &rule.name
                || frame.len() != contract.arity
                || inputs
                    .iter()
                    .map(String::as_str)
                    .ne(contract.inputs.iter().map(|x| x.0))
            {
                return Err("invalid special signature".into());
            }
            for &(child, arity) in contract.inputs {
                self.call(child, arity)?;
            }
            self.reads
                .extend(contract.tables.iter().map(|s| s.to_string()));
            Ok(())
        } else {
            self.expr(&rule.body, &mut frame)
        }
    }

    fn expr<'a>(&mut self, expr: &'a Expr, frame: &mut Vec<&'a str>) -> Result<(), String> {
        match expr {
            Expr::Eq { args } | Expr::Lt { args } | Expr::Le { args } => terms(args, frame.len()),
            Expr::Scan { name, args } => {
                if self.tables.get(name.as_str()) != Some(&args.len()) {
                    return Err(format!("bad scan {name}"));
                }
                self.reads.insert(name.clone());
                terms(args, frame.len())
            }
            Expr::Call { name, args } => {
                self.call(name, args.len())?;
                terms(args, frame.len())
            }
            Expr::And { args } | Expr::Or { args } => {
                if args.len() < 2 {
                    return Err("boolean operator needs two or more arguments".into());
                }
                for arg in args {
                    self.expr(arg, frame)?;
                }
                Ok(())
            }
            Expr::Not { body } => self.expr(body, frame),
            Expr::Exists { names, body } => {
                let start = frame.len();
                bind(frame, names)?;
                self.expr(body, frame)?;
                frame.truncate(start);
                Ok(())
            }
            Expr::Special { .. } => Err("unexpected special operator".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn public_signatures_and_transitive_reads() {
        let plan = Plan::embedded().unwrap();
        assert_eq!(plan.arity("R01"), Some(3));
        assert_eq!(plan.arity("R80"), Some(7));
        assert_eq!(plan.arity("R85"), Some(2));
        for private in ["R00", "R86", "R1", "typed", "supports", "typeDecl"] {
            assert_eq!(plan.arity(private), None);
        }
        assert_eq!(plan.rule("typed").unwrap().params.len(), 3);
        for (atom, table) in [
            ("R47", "premise"),
            ("R19", "literalType"),
            ("R69", "candidateAt"),
        ] {
            assert!(plan.rule(atom).unwrap().reads.iter().any(|s| s == table));
        }
    }

    #[test]
    fn natural_literals_are_exact_decimal_strings() {
        let n = "1844674407370955161600000000000000000001";
        let Term::Nat { value } = serde_json::from_value(json!({"op":"nat","value":n})).unwrap()
        else {
            panic!()
        };
        assert_eq!(value.to_string(), n);
        for bad in [
            json!(""),
            json!("1e2"),
            json!("+1"),
            json!("-1"),
            json!("1_0"),
            json!("02"),
            json!(2),
        ] {
            assert!(serde_json::from_value::<Term>(json!({"op":"nat","value":bad})).is_err());
        }
    }

    fn reject(edit: impl FnOnce(&mut Value)) {
        let mut v: Value = serde_json::from_str(EMBEDDED).unwrap();
        edit(&mut v);
        assert!(Plan::parse(&v.to_string()).is_err());
    }

    #[test]
    fn closed_format_and_dependency_checks() {
        reject(|p| p["format"] = json!("triai-plan/2"));
        reject(|p| p["schema"] = json!("triai/2"));
        reject(|p| p["rules"][0]["body"]["op"] = json!("inject"));
        reject(|p| p["rules"][0]["body"]["extra"] = json!(1));
        reject(|p| p["rules"][1]["name"] = json!("R01"));
        reject(|p| p["rules"][2]["params"] = json!(["rev", "kind", "obj", "extra"]));
        reject(|p| p["rules"][2]["params"] = json!(["kind", "rev", "obj"]));
        reject(|p| p["tables"][0]["arity"] = json!(5));
        reject(|p| p["tables"][0]["readers"] = json!([]));
        reject(|p| p["rules"][0]["reads"] = json!(["treeOf"]));
        reject(|p| p["rules"].as_array_mut().unwrap().swap(0, 1));
    }

    #[test]
    fn binders_slots_and_special_inputs() {
        reject(|p| p["rules"][0]["body"]["names"][0] = json!("repo"));
        reject(|p| p["rules"][0]["body"]["body"]["args"][0]["args"][0]["slot"] = json!(5));
        reject(|p| p["rules"][0]["body"]["body"]["args"][0]["args"] = json!([]));
        reject(|p| {
            let balanced = p["rules"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|r| r["name"] == "balanced")
                .unwrap();
            balanced["body"]["inputs"]
                .as_array_mut()
                .unwrap()
                .swap(1, 2);
        });
    }
}
