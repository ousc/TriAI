//! Shared call projection from compiler-expanded parameter order.
//! The adapter keeps the raw argument spans in addition to formal positions.
use crate::contract::{Diagnostic, Report};
use std::ops::Range;
use triai_core::package::{Nat, Row};

#[derive(Clone, Debug)]
pub struct Located {
    pub id: Nat,
    pub span: Range<usize>,
}

#[derive(Clone, Debug)]
pub struct Argument {
    pub value: Located,
    pub ty: Option<Nat>,
    /// None denotes a default supplied by the callee.
    pub written_position: Option<usize>,
}

pub struct Call {
    pub owner: Nat,
    pub site: Located,
    pub reference: Located,
    pub receiver: Option<Located>,
    pub written_count: usize,
    /// None means the compiler did not supply a complete expansion.
    pub expanded: Option<Vec<Argument>>,
}

pub struct Method {
    pub declaration: Located,
    pub slot: Option<Nat>,
    pub static_dispatch: bool,
    pub concrete: bool,
    pub parameters: Vec<(Located, Nat)>,
}

fn emit(out: &mut Report, source: &Located, name: &str, args: Vec<Nat>) {
    let row: Row = (name.into(), args);
    out.facts.push((row, source.span.clone()));
}

impl Method {
    pub fn project(&self) -> Report {
        let mut out = Report::default();
        let d = &self.declaration;
        emit(
            &mut out,
            d,
            "formalArity",
            vec![d.id.clone(), (self.parameters.len() as u64).into()],
        );
        if let Some(slot) = &self.slot {
            emit(&mut out, d, "slotKey", vec![d.id.clone(), slot.clone()]);
        }
        if self.static_dispatch {
            emit(&mut out, d, "staticMethod", vec![d.id.clone()]);
        }
        if self.concrete {
            emit(&mut out, d, "concrete", vec![d.id.clone()]);
        }
        for (i, (param, ty)) in self.parameters.iter().enumerate() {
            emit(
                &mut out,
                param,
                "formalAt",
                vec![d.id.clone(), (i as u64).into(), param.id.clone()],
            );
            emit(
                &mut out,
                param,
                "parameterType",
                vec![d.id.clone(), (i as u64).into(), ty.clone()],
            );
        }
        out
    }
}

impl Call {
    pub fn project(&self) -> Report {
        let mut out = Report::default();
        let site = &self.site;
        let name = &self.reference;
        emit(
            &mut out,
            site,
            "enclosing",
            vec![site.id.clone(), self.owner.clone()],
        );
        emit(&mut out, site, "tokenRole", vec![site.id.clone(), 3.into()]);
        emit(
            &mut out,
            name,
            "calleeName",
            vec![site.id.clone(), name.id.clone()],
        );
        if let Some(receiver) = &self.receiver {
            emit(
                &mut out,
                receiver,
                "receiverAt",
                vec![site.id.clone(), receiver.id.clone()],
            );
        }
        let valid = self.expanded.as_ref().filter(|args| {
            let mut written: Vec<_> = args.iter().filter_map(|a| a.written_position).collect();
            written.sort_unstable();
            written.into_iter().eq(0..self.written_count)
        });
        let Some(args) = valid else {
            out.diagnostics.push(Diagnostic {
                span: site.span.clone(),
                message: "incomplete argument expansion".into(),
            });
            return out;
        };
        emit(
            &mut out,
            name,
            "callArity",
            vec![name.id.clone(), (args.len() as u64).into()],
        );
        for (i, arg) in args.iter().enumerate() {
            let a = &arg.value;
            emit(
                &mut out,
                a,
                "childAt",
                vec![site.id.clone(), (i as u64).into(), a.id.clone()],
            );
            emit(
                &mut out,
                a,
                "syntaxChild",
                vec![site.id.clone(), 4.into(), a.id.clone()],
            );
            if let Some(ty) = &arg.ty {
                emit(
                    &mut out,
                    a,
                    "expects",
                    vec![name.id.clone(), (i as u64).into(), ty.clone()],
                );
            } else {
                out.diagnostics.push(Diagnostic {
                    span: a.span.clone(),
                    message: "missing argument type".into(),
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn node(id: u64) -> Located {
        Located {
            id: id.into(),
            span: id as usize..id as usize + 1,
        }
    }
    fn arg(id: u64, written_position: Option<usize>) -> Argument {
        Argument {
            value: node(id),
            ty: Some(5.into()),
            written_position,
        }
    }
    fn call() -> Call {
        Call {
            owner: 9.into(),
            site: node(10),
            reference: node(11),
            receiver: Some(node(12)),
            written_count: 2,
            expanded: Some(vec![arg(13, Some(1)), arg(14, None), arg(15, Some(0))]),
        }
    }
    fn has(r: &Report, n: &str, values: &[u64]) -> bool {
        r.facts.iter().any(|((name, args), _)| {
            name == n
                && args
                    .iter()
                    .cloned()
                    .eq(values.iter().copied().map(Nat::from))
        })
    }
    #[test]
    fn default_and_named_arguments_match_formal_positions() {
        let report = call().project();
        assert!(has(&report, "enclosing", &[10, 9]));
        assert!(has(&report, "receiverAt", &[10, 12]));
        assert!(has(&report, "callArity", &[11, 3]));
        assert!(has(&report, "childAt", &[10, 0, 13]));
        assert!(has(&report, "childAt", &[10, 1, 14]));
        assert!(has(&report, "childAt", &[10, 2, 15]));
        assert!(has(&report, "expects", &[11, 2, 5]));
        assert!(!has(&report, "childAt", &[11, 2, 15]));
        let method = Method {
            declaration: node(2),
            slot: Some(7.into()),
            static_dispatch: false,
            concrete: true,
            parameters: vec![
                (node(3), 5.into()),
                (node(4), 5.into()),
                (node(6), 5.into()),
            ],
        };
        let m = method.project();
        assert!(has(&m, "formalAt", &[2, 2, 6]));
        assert!(has(&m, "parameterType", &[2, 2, 5]));
        assert!(has(&m, "slotKey", &[2, 7]));
        assert!(!has(&m, "staticMethod", &[2]));
    }
    #[test]
    fn unresolved_or_duplicate_positions_leave_diagnostics() {
        for expanded in [None, Some(vec![arg(1, Some(0)), arg(2, Some(0))])] {
            let r = Call { expanded, ..call() }.project();
            assert_eq!(r.diagnostics.len(), 1);
            assert!(!r.facts.iter().any(|((n, _), _)| matches!(
                n.as_str(),
                "childAt" | "callArity" | "completeScope"
            )));
        }
    }
}
