//! Counterexamples for the opt-in two-module rule. A syntactically valid
//! program outside this subset cannot supply evidence of a direct binding.
use super::parse;

const APP: &str =
    "import { _fetch7 } from 'api';\nexport function call_7(): number { return _fetch7(); }";
const LIB: &str = "export function _fetch7(): number { return 42; }";

fn reject(app: &str, lib: &str) {
    assert!(
        parse::parse(app.as_bytes(), lib.as_bytes()).is_none(),
        "unexpected binding for {app:?} and {lib:?}"
    );
}

#[test]
fn only_the_explicit_named_import_can_bind_the_slot() {
    for specifier in [
        "'./api'", "'../api'", "'api.ets'", "'api/index'", "'API'", "'api '",
        "'api\\0'", "'\\x61pi'", "`api`", "\"api\"", "api", "'api' + ''",
    ] {
        reject(&APP.replace("'api'", specifier), LIB);
    }
    for import in [
        "import _fetch7 from 'api';",
        "import * as _fetch7 from 'api';",
        "import type { _fetch7 } from 'api';",
        "import { original as _fetch7 } from 'api';",
        "import { _fetch7, other } from 'api';",
        "import { _fetch7, } from 'api';",
        "export { _fetch7 } from 'api';",
        "import { _fetch7 } from 'api'; import { _fetch7 } from 'other';",
    ] {
        let (_, function) = APP.split_once('\n').unwrap();
        reject(&format!("{import}\n{function}"), LIB);
    }
}

#[test]
fn reject_shadowing_unbound_names_and_non_direct_calls() {
    reject(&APP.replace("call_7", "_fetch7"), LIB);
    reject(&APP.replace("call_7()", "call_7(_fetch7: number)"), LIB);
    reject(&APP.replace("return", "const _fetch7 = call_7; return"), LIB);
    reject(&APP.replacen("_fetch7", "_Fetch7", 1), LIB);
    reject(APP, &LIB.replace("_fetch7", "_fetch70"));
    for expr in [
        "_fetch", "call_7()", "_fetch7", "api._fetch7()", "_fetch7?.()", "(_fetch7)()",
        "_fetch7(1)", "_fetch7()()", "_fetch7() + 1", "_fetch7(); _fetch7()",
    ] {
        reject(&APP.replace("_fetch7()", expr), LIB);
    }
    for invalid in [
        LIB.replace("export ", ""), LIB.replace("export ", "export default "),
        LIB.replace("function", "async function"), LIB.replace("()", "(v: number)"),
        LIB.replace("number", "any"), format!("{LIB}\n{LIB}"),
        "export { _fetch7 } from 'other';".into(),
    ] {
        reject(APP, &invalid);
    }
}

#[test]
fn invalid_identifiers_do_not_bind_even_if_all_spellings_match() {
    for name in [
        "", "7fetch", "a-b", "$fetch", "a.b", "a b", "读取", "a\u{200d}b", "\\u0061",
        "class", "export", "enum", "this", "true", "null", "return", "with", "await",
        "yield", "implements", "interface", "arguments", "eval", "struct", "namespace",
        "readonly", "declare", "async", "type",
    ] {
        reject(&APP.replace("_fetch7", name), &LIB.replace("_fetch7", name));
        reject(&APP.replace("call_7", name), LIB);
    }
}

#[test]
fn lexical_boundaries_and_automatic_semicolon_insertion_matter() {
    for gap in ["", " ", "\t", " \t "] {
        reject(&APP.replace(";\n", gap), LIB);
    }
    for gap in ["", "\n", "\r", "\r\n", "\t\n ", "\u{2028}", "\u{2029}"] {
        let keyword = format!("return{gap}");
        reject(&APP.replace("return ", &keyword), LIB);
        reject(APP, &LIB.replace("return ", &keyword));
    }
    for changes in [
        ("export function", "exportfunction"), ("function ", "function"),
        ("import", "imported"), ("from", "fromage"), ("number", "numberValue"),
        ("return ", "return /* comment */ "), ("_fetch7()", "_fetch7// comment\n()"),
    ] {
        reject(&APP.replace(changes.0, changes.1), LIB);
    }
}

#[test]
fn literal_must_be_a_canonical_nonnegative_i32() {
    for literal in [
        "", "-1", "-0", "+1", "00", "042", "4_2", "4.2", "4e2", "0x2a", "42n",
        "4 2", "42 + 1", "(42)", "2147483648", "4294967296", "18446744073709551616",
        "４２", "NaN", "Infinity", "42/* omitted */",
    ] {
        reject(APP, &LIB.replace("42", literal));
    }
}

#[test]
fn both_files_must_be_consumed_in_full_within_budget() {
    assert!(parse::parse(APP.as_bytes(), LIB.as_bytes()).is_some());
    for (sample, is_root) in [(APP, true), (LIB, false)] {
        let accepts = |bytes: &[u8]| {
            if is_root {
                parse::parse(bytes, LIB.as_bytes()).is_some()
            } else {
                parse::parse(APP.as_bytes(), bytes).is_some()
            }
        };
        for end in 0..sample.len() {
            assert!(!accepts(&sample.as_bytes()[..end]));
        }
        for suffix in ["\0", ";", "// end", "\n/* end */", "\nexport const tail = 1;"] {
            assert!(!accepts(format!("{sample}{suffix}").as_bytes()));
        }
        let mut bytes = sample.as_bytes().to_vec();
        bytes.push(0xff);
        assert!(!accepts(&bytes));
        bytes.pop();
        bytes.resize(65_536, b' ');
        assert!(accepts(&bytes));
        bytes.push(b' ');
        assert!(!accepts(&bytes));
    }
}
