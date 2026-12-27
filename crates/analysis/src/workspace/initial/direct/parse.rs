//! Recognize the entire opt-in two-module subset. No recovery, skipped
//! comments, identifier escapes or inference from nearby source ranges.
use super::*;

const LIMIT: usize = 65_536;

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        (bytes.len() <= LIMIT).then_some(Self { bytes, at: 0 })
    }

    fn space(&mut self) -> bool {
        let mut newline = false;
        while let Some(&b) = self.bytes.get(self.at) {
            match b {
                b' ' | b'\t' => {}
                b'\r' | b'\n' => newline = true,
                _ => break,
            }
            self.at += 1;
        }
        newline
    }

    fn gap(&mut self, allow_newline: bool) -> Option<()> {
        let before = self.at;
        let newline = self.space();
        (self.at > before && (allow_newline || !newline)).then_some(())
    }

    fn token(&mut self, literal: &[u8]) -> Option<()> {
        self.space();
        if !self.bytes[self.at..].starts_with(literal) { return None; }
        self.at += literal.len();
        Some(())
    }

    fn name(&mut self) -> Option<Range<usize>> {
        self.space();
        let start = self.at;
        let first = *self.bytes.get(start)?;
        if !first.is_ascii_alphabetic() && first != b'_' { return None; }
        while self.bytes.get(self.at).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
            self.at += 1;
        }
        let span = start..self.at;
        let text = std::str::from_utf8(&self.bytes[span.clone()]).ok()?;
        (!reserved(text)).then_some(span)
    }

    fn import(&mut self) -> Option<(Range<usize>, Range<usize>)> {
        self.space();
        let start = self.at;
        self.token(b"import")?;
        self.token(b"{")?;
        let imported = self.name()?;
        self.token(b"}")?;
        self.token(b"from")?;
        self.token(b"'api'")?;
        let statement = start..self.at;
        let newline = self.space();
        if self.bytes.get(self.at) == Some(&b';') {
            self.at += 1;
        } else if !newline {
            return None;
        }
        Some((statement, imported))
    }

    fn function(&mut self) -> Option<(usize, Range<usize>)> {
        self.space();
        let start = self.at;
        self.token(b"export")?;
        self.gap(true)?;
        self.token(b"function")?;
        self.gap(true)?;
        let name = self.name()?;
        self.token(b"(")?;
        self.token(b")")?;
        self.token(b":")?;
        self.token(b"number")?;
        self.token(b"{")?;
        self.token(b"return")?;
        // A line terminator here would turn the call into a separate
        // statement through automatic semicolon insertion.
        self.gap(false)?;
        Some((start, name))
    }

    fn number(&mut self) -> Option<()> {
        let start = self.at;
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        let digits = &self.bytes[start..self.at];
        if !(1..=10).contains(&digits.len()) || (digits.len() > 1 && digits[0] == b'0') {
            return None;
        }
        std::str::from_utf8(digits).ok()?.parse::<i32>().ok()?;
        Some(())
    }

    fn finish(mut self) -> Option<()> {
        self.space();
        if self.bytes.get(self.at) == Some(&b';') { self.at += 1; }
        self.token(b"}")?;
        self.space();
        (self.at == self.bytes.len()).then_some(())
    }
}

// Exclude strict-mode binding restrictions and contextual TypeScript/ArkTS
// keywords as well. A rejected file retains the ordinary syntax observations.
fn reserved(name: &str) -> bool {
    matches!(name,
        "abstract" | "accessor" | "any" | "arguments" | "as" | "assert" | "asserts"
        | "async" | "await" | "bigint" | "boolean" | "break" | "case" | "catch"
        | "class" | "const" | "constructor" | "continue" | "debugger" | "declare"
        | "default" | "delete" | "do" | "else" | "enum" | "eval" | "export"
        | "extends" | "false" | "finally" | "for" | "from" | "function" | "get"
        | "global" | "if" | "implements" | "import" | "in" | "infer" | "instanceof"
        | "interface" | "intrinsic" | "is" | "keyof" | "let" | "module" | "namespace"
        | "never" | "new" | "null" | "number" | "object" | "of" | "out" | "override"
        | "package" | "private" | "protected" | "public" | "readonly" | "require"
        | "return" | "satisfies" | "set" | "static" | "string" | "struct" | "super"
        | "switch" | "symbol" | "this" | "throw" | "true" | "try" | "type" | "typeof"
        | "undefined" | "unique" | "unknown" | "using" | "var" | "void" | "while"
        | "with" | "yield"
    )
}

pub(super) fn parse(app: &[u8], lib: &[u8]) -> Option<Spans> {
    let mut root = Parser::new(app)?;
    let mut api = Parser::new(lib)?;
    let (import, imported) = root.import()?;
    let (_, owner) = root.function()?;
    let reference = root.name()?;
    root.token(b"(")?;
    root.token(b")")?;
    let call = reference.start..root.at;
    root.finish()?;
    let (export_start, declaration) = api.function()?;
    api.number()?;
    api.finish()?;
    let name = &app[imported.clone()];
    if name == &app[owner.clone()] || name != &app[reference.clone()]
        || name != &lib[declaration.clone()]
    {
        return None;
    }
    Some(Spans { import, imported, owner, reference, call, declaration, export_start })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_distinct_import_declaration_reference_and_expression_ranges() {
        let app = b"\r\n import { _Read4 } from 'api' \r\n export function Use5 ( ) : number {\n return\t_Read4 ( )\n}\t";
        let lib = b"  export function _Read4():number{return 2147483647;}\r\n";
        let spans = parse(app, lib).unwrap();
        assert_eq!(&app[spans.import], b"import { _Read4 } from 'api'");
        assert_eq!(&app[spans.imported], b"_Read4");
        assert_eq!(&app[spans.owner.clone()], b"Use5");
        assert!(spans.owner.end < spans.reference.start);
        assert_eq!(spans.reference.start, spans.call.start);
        assert_eq!(&app[spans.reference], b"_Read4");
        assert_eq!(&app[spans.call], b"_Read4 ( )");
        assert_eq!(spans.export_start, 2);
        assert_eq!(&lib[spans.declaration], b"_Read4");
    }

    #[test]
    fn compact_terminated_import_and_zero_with_independent_size_limits() {
        let mut app = b"import{read}from'api';export function run():number{return read();}".to_vec();
        let mut lib = b"export function read():number{return 0}".to_vec();
        app.resize(LIMIT, b' ');
        lib.resize(LIMIT, b'\n');
        let spans = parse(&app, &lib).unwrap();
        assert_eq!(&app[spans.import], b"import{read}from'api'");
        assert_eq!(&app[spans.call], b"read()");
        assert_eq!(spans.export_start, 0);
    }
}
