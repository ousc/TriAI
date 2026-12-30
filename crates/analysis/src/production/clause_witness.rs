//! Finite clause witnesses. Inputs must already be bound to their commits and
//! byte ranges. A witness describes a local source pattern, never runtime
//! reachability, exception priority, or conformance of the whole program.
use std::collections::BTreeMap;

fn ident(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// Keep token boundaries across comments. A string is an opaque argument,
// not empty space that could join two unrelated fragments.
fn lex(mut src: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    while !src.is_empty() {
        src = src.trim_start();
        if src.is_empty() {
            break;
        }
        if src.starts_with("//") {
            let (comment, rest) = src.split_once('\n')?;
            if comment.trim_end().ends_with('\\') {
                return None;
            }
            src = rest;
            continue;
        }
        if let Some(block) = src.strip_prefix("/*") {
            let (comment, rest) = block.split_once("*/")?;
            if comment.contains("/*") {
                return None;
            }
            src = rest;
            continue;
        }
        // A bounded context may start in the tail of a block comment.
        // No token before that terminator is suitable as a guard.
        if let Some(rest) = src.strip_prefix("*/") {
            out.clear();
            src = rest;
            continue;
        }
        if src.starts_with("R\"") || src.starts_with("\"\"\"") {
            return None;
        }
        let bytes = src.as_bytes();
        if matches!(bytes[0], b'"' | b'\'') {
            let mut i = 1;
            while *bytes.get(i)? != bytes[0] {
                if bytes[i] == b'\n' {
                    return None;
                }
                if bytes[i] == b'\\' {
                    i += 1
                }
                i += 1;
            }
            out.push("<literal>");
            src = &src[i + 1..];
            continue;
        }
        let n = bytes
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
            .count();
        let n = if n > 0 {
            n
        } else if ["->", "=>", "::", "&&", "||", ">=", "<=", "==", "!="]
            .iter()
            .any(|op| src.starts_with(*op))
        {
            2
        } else {
            src.chars().next()?.len_utf8()
        };
        out.push(&src[..n]);
        src = &src[n..];
    }
    Some(out)
}

// A repeated $slot must bind the same identifier, including the value tested
// by the guard and the subject handed to the diagnostic.
fn pattern(code: &[&str], spec: &str) -> bool {
    let mut vars = BTreeMap::new();
    let mut words = spec.split_ascii_whitespace();
    for &token in code {
        let Some(word) = words.next() else {
            return false;
        };
        if word.starts_with('$') {
            if !ident(token) || *vars.entry(word).or_insert(token) != token {
                return false;
            }
        } else if token != word {
            return false;
        }
    }
    words.next().is_none()
}
fn suffix(code: &[&str], spec: &str) -> bool {
    let n = spec.split_ascii_whitespace().count();
    code.len() >= n && pattern(&code[code.len() - n..], spec)
}
fn parent(code: &[&str], guard: &str) -> bool {
    let mut stack = Vec::new();
    for (i, t) in code.iter().enumerate() {
        match *t {
            "{" => stack.push(i),
            "}" => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.len() >= 2 && suffix(&code[..=stack[stack.len() - 2]], guard)
}
fn diagnostic(doc: &str, c: &[&str]) -> bool {
    let Some(pos) = c
        .iter()
        .rposition(|s| matches!(*s, "Diagnose" | "ParseDiagnoseRefactor"))
    else {
        return false;
    };
    let parser = c[pos] == "ParseDiagnoseRefactor";
    let (guard, call) = if parser {
        c.split_at(pos)
    } else {
        c.split_at(pos.saturating_sub(2))
    };
    let namespace = if parser {
        "DiagKindRefactor"
    } else {
        "DiagKind"
    };
    let Some(id) = call
        .windows(4)
        .find(|w| w[0] == namespace && w[1] == "::" && w[3] == ",")
        .map(|w| w[2])
    else {
        return false;
    };
    let doc = doc.to_ascii_lowercase();
    if parser {
        if !call.starts_with(&[
            "ParseDiagnoseRefactor",
            "(",
            "DiagKindRefactor",
            "::",
            id,
            ",",
        ]) {
            return false;
        }
        let foreign = doc.contains("foreign")
            && parent(guard, "if ( $d . TestAnyAttr ( Attribute :: FOREIGN ) ) {");
        return match id {
            "parse_intrinsic_function_cannot_have_body" => {
                doc.contains("@intrinsic must not have a function body")
                    && parent(guard, "if ( $d . TestAttr ( Attribute :: INTRINSIC ) ) {")
                    && suffix(guard, "if ( $b && $b -> body ) {")
            }
            "parse_foreign_func_should_not_be_generic" => {
                foreign
                    && doc.contains("foreign keyword may mark only a non-generic function")
                    && suffix(guard, "if ( $d . TestAttr ( Attribute :: GENERIC ) ) {")
            }
            "parse_foreign_function_with_body" => {
                foreign
                    && doc.contains("foreign function is a declaration without a body")
                    && suffix(guard, "if ( $b -> body ) {")
            }
            "parse_foreign_func_must_declare_return_type" => {
                foreign
                    && doc.contains("return types must be specified")
                    && guard.iter().rposition(|s| *s == "if").is_some_and(|i| {
                        guard.len() >= i + 8
                            && pattern(&guard[i..i + 8], "if ( ! $b -> retType ) {")
                    })
            }
            _ => false,
        };
    }
    let Some((subject, rest)) = call.split_first_chunk::<4>() else {
        return false;
    };
    if subject != &["diag", ".", "Diagnose", "("] {
        return false;
    }
    let ptr = rest.starts_with(&["*"]);
    let [name, ",", "DiagKind", "::", _, ",", ..] = rest.strip_prefix(&["*"]).unwrap_or(rest)
    else {
        return false;
    };
    if !ident(name) {
        return false;
    }
    match id {
        "sema_static_members_cannot_call_members" => {
            doc.contains("static member function cannot")
                && doc.contains("call instance member functions")
                && doc.contains("super")
                && doc.contains("this")
                && (suffix(
                    guard,
                    "if ( $f && $f -> TestAttr ( Attribute :: STATIC ) ) {",
                ) || ptr
                    && suffix(
                        guard,
                        &format!(
                            "if ( isStaticMethod && ( {name} -> isSuper || {name} -> isThis ) ) {{"
                        ),
                    ))
        }
        "sema_cfunc_cannot_capture_var" => {
            doc.contains("cfunc lambda cannot capture variables")
                && ptr
                && (suffix(
                    guard,
                    &format!("if ( IsCapturedInCFuncLambda ( $ctx , * {name} ) ) {{"),
                ) || suffix(
                    guard,
                    &format!("; {name} && IsCapturedInCFuncLambda ( $ctx , * {name} ) ) {{"),
                ))
        }
        "sema_abstract_class_can_not_be_instantiated" => {
            doc.contains("abstract class cannot be instantiated")
                && suffix(
                    guard,
                    "if ( $d && $d -> TestAttr ( Attribute :: ABSTRACT ) && ! isSuper && ! isThis ) {",
                )
        }
        _ => false,
    }
}

fn contract(doc: &str, c: &[&str], cj: bool) -> bool {
    if !cj {
        let Some(i) = c.iter().rposition(|s| {
            matches!(
                *s,
                "RaiseArithmeticException"
                    | "RaiseTypeCastOverflowError"
                    | "RaiseOverflowException"
            )
        }) else {
            return false;
        };
        if !c.ends_with(&[")", ";"])
            || c.get(i + 1) != Some(&"(")
            || c[i..c.len() - 1]
                .iter()
                .any(|s| matches!(*s, ";" | "{" | "}"))
        {
            return false;
        }
        if c[i] == "RaiseArithmeticException" {
            return doc.contains("除数为0时，抛出算术异常")
                && suffix(
                    &c[..i],
                    "( $op == OpCode :: BIN_DIV || $op == OpCode :: BIN_DIV_EXC ) { if ( a2 . content == 0 ) {",
                );
        }
        return doc.contains("整数类型之间的双向转换")&&doc.contains("超出")&&doc.contains("溢出")&&doc.contains("抛出异常")&&["","CHIR :: "].iter().any(|ns|suffix(&c[..i],&format!("bool $flag = {ns}OverflowChecker :: IsTypecastOverflowForInt < $from , $to > ( $arg , & $result , $policy ) ; if ( $flag && $policy == OverflowStrategy :: THROWING ) {{")));
    }
    let Some(i) = c.iter().rposition(|s| *s == "throw") else {
        return false;
    };
    if !matches!(
        &c[i..],
        ["throw", _, "(", ")"] | ["throw", _, "(", "<literal>", ")"]
    ) {
        return false;
    }
    let before = &c[..i];
    let signature = || {
        let f = before.iter().rposition(|s| *s == "func")?;
        let end = before[f..].iter().position(|s| *s == "{")? + f;
        Some((&before[f..end], &before[end..]))
    };
    match c[i+1]{
        "IndexOutOfBoundsException" if doc.contains("索引越界")&&doc.contains("异常")=>{
            let Some((sig,body))=signature()else{return false};
            let Some(close)=sig.iter().position(|s|*s==")") else{return false};
            sig[..close].windows(3).any(|w|w==["index",":","Int64"])&&
                ["{ if ( index < 0 || index >= size ) {","{ if ( index < 0 || index >= $owner . size ) {","{ if ( index >= size || index < 0 ) {"].iter().any(|g|pattern(body,g))
        }
        "ArithmeticException" if doc.contains("除数为0时，抛出算术异常")=>{
            let Some((sig,body))=signature()else{return false};
            sig.starts_with(&["func","div","(","thatInt",":","UInt64",",","thatArr",":","Array","<","UInt32",">"])&&pattern(body,"{ if ( thatInt == 0 && thatArr . size == 0 ) {")
        }
        "NoneValueException" if doc.contains("Option")&&doc.contains("getOrThrow")&&doc.contains("解构")=>
            ["","@ Frozen "].iter().any(|a|suffix(before,&format!("enum Option < $T > {{ Some ( $T ) | None {a}public func getOrThrow ( ) : $T {{ match ( this ) {{ case Some ( $v ) => $v case None =>"))),
        "TimeoutException" if doc.contains("Future<T>")&&doc.contains("get(timeout:Duration)")&&doc.contains("否则抛出")&&doc.contains("TimeoutException")=>
            suffix(before,"func get ( $t : Duration ) : $T { if ( $t <= Duration . Zero ) { return get ( ) } let $ready = unsafe { futureIsComplete ( this ) } if ( ! $ready ) { unsafe { futureWait ( this , $t . toNanoseconds ( ) ) } let $done = unsafe { futureIsComplete ( this ) } if ( ! $done ) {"),
        _=>false,
    }
}

pub fn verify(kind: &str, from: &str, to: &str, target_path: &str) -> bool {
    if !matches!(kind, "约束诊断" | "异常处理" | "条款实现")
        || from.lines().count() != 1
        || from.chars().count() > 4096
        || to.len() > 131072
        || to.lines().count() > 33
        || from.contains("<!--")
        || from.trim_start().starts_with("//")
    {
        return false;
    }
    let Some((_, ext)) = target_path.rsplit_once('.') else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "cj" | "cpp" | "cc" | "h" | "hpp" | "cxx" | "hxx"
    ) {
        return false;
    }
    let Some(code) = lex(to.trim_end()) else {
        return false;
    };
    let doc = from.replace('`', "");
    let last = to.lines().last().unwrap_or("").trim();
    if kind != "异常处理"
        && ext != "cj"
        && (last.starts_with("diag.Diagnose(") || last.starts_with("ParseDiagnoseRefactor("))
        && diagnostic(&doc, &code)
    {
        return true;
    }
    kind != "约束诊断"
        && contract(
            &doc.split_whitespace().collect::<String>(),
            &code,
            ext == "cj",
        )
}

#[cfg(test)]
mod tests {
    use super::verify;

    #[test]
    fn diagnostic_requires_positive_guard_and_the_same_reference() {
        let doc = "A CFunc lambda cannot capture variables.";
        let code = "if (IsCapturedInCFuncLambda(scope, *item)) {\ndiag.Diagnose(*item, DiagKind::sema_cfunc_cannot_capture_var, item);";
        let check = |source: &str| verify("约束诊断", doc, source, "checker.cc");
        assert!(check(code));
        assert!(!check(&code.replace("(*item,", "(*other,")));
        assert!(!check(&code.replace("if (", "if (!")));
        assert!(!check(&format!("/* {code} */")));
        assert!(!check(code.lines().last().unwrap()));
    }

    #[test]
    fn index_exception_requires_the_bounds_guard() {
        let doc = "异常包括索引越界。";
        let code = "func read(index: Int64): Element { if (index < 0 || index >= data.size) { throw IndexOutOfBoundsException()";
        assert!(verify("条款实现", doc, code, "lib.cj"));
        assert!(!verify("条款实现", doc, &code.replace(">=", ">"), "lib.cj"));
        assert!(!verify("条款实现", doc, code, "lib.md"));
        assert!(!verify("条款实现", "索引", code, "lib.cj"));
    }
}
