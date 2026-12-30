//! Conservative C++ conversion ranking for ordinary free/static calls.
//!
//! Inputs are semantic facts for one pinned translation unit. The caller must
//! establish lookup (including ADL), visibility, canonical types and candidate
//! identity before using this module. A header scan, arity match or name match
//! supplies neither a complete overload set nor the argument types.
//!
//! Scope: built-in by-value arguments and parameters, no constrained functions,
//! rewritten operators, implicit object ranking or user-defined conversions.
//! See C++ [over.match.best.general] and [over.ics.rank].

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completeness {
    Unknown,
    /// All distinct declarations that could participate have been accounted
    /// for, with redeclarations merged, for this call and compilation context.
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Bool,
    SignedShort,
    Int,
    UnsignedInt,
    Long,
    Float,
    Double,
    /// Pointer to an unqualified object, with a canonical pointee identity.
    ObjectPointer(u64),
    /// Includes references, unknown qualifiers, classes, enums and aliases
    /// whose canonical type is unavailable.
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Argument {
    /// A typed ordinary expression known not to be a null pointer constant.
    /// Do not use this for a zero literal, NULL, nullptr or braced initializer.
    Value(Type),
    IntegerZeroLiteral,
    NullPointer,
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub parameters: &'a [Type],
    /// Number of fixed parameters before any trailing defaults.
    pub required: usize,
    pub is_template: bool,
    pub variadic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Exact,
    Promotion,
    Conversion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sequence {
    Standard(Rank),
    Impossible,
    Unknown,
}

/// Do not compare Unknown as though it were a worse conversion.
pub fn conversion(arg: Argument, target: Type) -> Sequence {
    use Sequence::{Impossible, Standard, Unknown};
    use Type::*;
    let Argument::Value(source) = arg else {
        return Unknown;
    };
    match (source, target) {
        (Unsupported, _) | (_, Unsupported) => Unknown,
        (a, b) if a == b => Standard(Rank::Exact),
        (Bool | SignedShort, Int) | (Float, Double) => Standard(Rank::Promotion),
        (ObjectPointer(_), Bool) => Standard(Rank::Conversion),
        // Distinct pointees can involve inheritance or qualification. An
        // identity mismatch alone does not establish non-viability.
        (ObjectPointer(_), ObjectPointer(_)) => Unknown,
        (ObjectPointer(_), _) | (_, ObjectPointer(_)) => Impossible,
        _ => Standard(Rank::Conversion),
    }
}

/// C++ requires at least one strict improvement and no worse argument.
/// Summing ranks or comparing tuples lexicographically changes this relation.
pub fn dominates(a: &[Rank], b: &[Rank]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| x <= y)
        && a.iter().zip(b).any(|(x, y)| x < y)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    IncompleteLookup,
    UnknownArgument,
    ZeroLiteral,
    NullPointer,
    Template,
    Variadic,
    InvalidArity,
    DefaultArgument,
    UnknownConversion,
    NoStrictWinner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Index in the original slice. This ranks source declarations only.
    /// It cannot establish linking, runtime dispatch or an observed call.
    UniqueWithinSubset {
        index: usize,
        ranks: Vec<Rank>,
    },
    NoViableWithinSubset,
    Unresolved(Reason),
}

pub fn resolve(
    completeness: Completeness,
    arguments: &[Argument],
    candidates: &[Candidate<'_>],
) -> Decision {
    use Decision::{NoViableWithinSubset, UniqueWithinSubset, Unresolved};
    if completeness != Completeness::Complete {
        return Unresolved(Reason::IncompleteLookup);
    }
    for arg in arguments {
        match arg {
            Argument::IntegerZeroLiteral => return Unresolved(Reason::ZeroLiteral),
            Argument::NullPointer => return Unresolved(Reason::NullPointer),
            Argument::Unknown | Argument::Value(Type::Unsupported) => {
                return Unresolved(Reason::UnknownArgument);
            }
            Argument::Value(_) => {}
        }
    }
    let mut viable = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.is_template {
            return Unresolved(Reason::Template);
        }
        if candidate.variadic {
            return Unresolved(Reason::Variadic);
        }
        let fixed = candidate.parameters.len();
        if candidate.required > fixed {
            return Unresolved(Reason::InvalidArity);
        }
        if arguments.len() < candidate.required || arguments.len() > fixed {
            continue;
        }
        if arguments.len() < fixed {
            return Unresolved(Reason::DefaultArgument);
        }
        let mut ranks = Vec::with_capacity(fixed);
        for (&arg, &param) in arguments.iter().zip(candidate.parameters) {
            match conversion(arg, param) {
                Sequence::Standard(rank) => ranks.push(rank),
                Sequence::Impossible => break,
                Sequence::Unknown => return Unresolved(Reason::UnknownConversion),
            }
        }
        if ranks.len() == fixed {
            viable.push((index, ranks));
        }
    }
    if viable.is_empty() {
        return NoViableWithinSubset;
    }
    // A universal winner must survive this pass. A survivor alone is
    // insufficient because two sequences may be incomparable.
    let mut best = 0;
    for i in 1..viable.len() {
        if dominates(&viable[i].1, &viable[best].1) {
            best = i;
        }
    }
    let (index, ranks) = viable.swap_remove(best);
    if viable.iter().all(|(_, other)| dominates(&ranks, other)) {
        UniqueWithinSubset { index, ranks }
    } else {
        Unresolved(Reason::NoStrictWinner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Argument::Value;
    use Completeness::Complete;
    use Decision::Unresolved;
    use Type::*;

    fn fixed(parameters: &[Type]) -> Candidate<'_> {
        Candidate {
            parameters,
            required: parameters.len(),
            is_template: false,
            variadic: false,
        }
    }

    #[test]
    fn promotion_wins_but_crossed_arguments_and_ties_do_not() {
        let choices = [fixed(&[Long]), fixed(&[Int])];
        assert_eq!(
            resolve(Complete, &[Value(SignedShort)], &choices),
            Decision::UniqueWithinSubset {
                index: 1,
                ranks: vec![Rank::Promotion]
            }
        );
        let crossed = [fixed(&[Int, Long]), fixed(&[Long, Int])];
        assert_eq!(
            resolve(Complete, &[Value(Int), Value(Int)], &crossed),
            Unresolved(Reason::NoStrictWinner)
        );
        assert_eq!(
            resolve(Complete, &[Value(Double)], &choices),
            Unresolved(Reason::NoStrictWinner)
        );
    }

    #[test]
    fn hidden_competitors_and_missing_arguments_stay_open() {
        let a = fixed(&[Int]);
        let args = [Value(Int)];
        assert_eq!(
            resolve(Completeness::Unknown, &args, &[a]),
            Unresolved(Reason::IncompleteLookup)
        );
        for (other, why) in [
            (
                Candidate {
                    is_template: true,
                    ..a
                },
                Reason::Template,
            ),
            (
                Candidate {
                    variadic: true,
                    ..a
                },
                Reason::Variadic,
            ),
            (
                Candidate {
                    required: 1,
                    ..fixed(&[Int, Int])
                },
                Reason::DefaultArgument,
            ),
            (fixed(&[Unsupported]), Reason::UnknownConversion),
        ] {
            assert_eq!(resolve(Complete, &args, &[a, other]), Unresolved(why));
        }
    }

    #[test]
    fn zero_literal_is_distinct_from_an_ordinary_integer_expression() {
        let choices = [fixed(&[ObjectPointer(1)]), fixed(&[Int])];
        assert_eq!(
            resolve(Complete, &[Argument::IntegerZeroLiteral], &choices),
            Unresolved(Reason::ZeroLiteral)
        );
        assert_eq!(
            resolve(Complete, &[Argument::NullPointer], &choices),
            Unresolved(Reason::NullPointer)
        );
        assert_eq!(
            resolve(Complete, &[Value(ObjectPointer(2))], &choices),
            Unresolved(Reason::UnknownConversion)
        );
        assert_eq!(
            resolve(Complete, &[Value(Int)], &choices[..1]),
            Decision::NoViableWithinSubset
        );
    }
}
