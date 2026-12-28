//! Replay ABI observations against a selected compiler output. Slot numbers
//! refer to lowered LLVM formals, not to guessed source parameter positions.
//! Function table writes are alternatives; none is presumed to have won.
use super::{Error, Function, Id, Inventory, Result, ir, machine, object};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub size: usize,
    pub alignment: usize,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    Scalar(String),
    Pointer,
    Array(usize, Box<Layout>),
    Record(Vec<(usize, Layout)>),
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Passing {
    Value,
    Address,
    /// Compiler-managed private copy. Do not alias it back to the caller.
    ByVal,
    ReturnBuffer,
}

#[derive(Debug)]
pub struct Slot {
    pub formal: usize,
    /// Ordinal among non-hidden lowered inputs, not a source-level index.
    pub input: Option<usize>,
    pub passing: Passing,
    pub representation: Layout,
    pub pointee: Option<Layout>,
    pub required_alignment: Option<usize>,
    /// Only when determined by the target's integer calling convention.
    pub register: Option<&'static str>,
}

#[derive(Debug)]
pub struct Signature {
    pub slots: Vec<Slot>,
    pub direct_result: Option<Layout>,
    pub variadic: bool,
}

#[derive(Debug)]
pub struct Argument<'a> {
    pub slot: &'a Slot,
    pub operand: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cell {
    pub global: String,
    pub byte_offset: usize,
}

#[derive(Debug)]
pub enum Action {
    Initialize { cell: Cell, value: String },
    Read { cell: Cell },
    Allocate,
    Release,
    Forward { callee: String },
    Indirect { read: usize },
    Convert { preserve:bool },
    Return,
}

#[derive(Debug)]
pub struct Step {
    pub function: Option<usize>,
    pub span: Range<usize>,
    pub action: Action,
    pub result: Option<String>,
    pub operands: Vec<String>,
}

#[derive(Debug)]
pub struct Analysis {
    pub target: Id,
    pub module: Id,
    functions: BTreeMap<String, usize>,
    pub signatures: Vec<Result<Signature>>,
    pub steps: Vec<Step>,
    pub writes: BTreeMap<Cell, Vec<usize>>,
    pub unresolved: Vec<Range<usize>>,
}

impl Analysis {
    /// Pair the lowered operands of one direct wrapper call with its own
    /// selected IR declaration. A hidden result buffer consumes a formal but
    /// never consumes a user input ordinal. Keep variadic tails unresolved.
    pub fn arguments(&self, call: usize) -> Result<Vec<Argument<'_>>> {
        let step = self.steps.get(call).ok_or(Error::Missing)?;
        let Action::Forward { callee } = &step.action else { return Err(Error::Unsupported) };
        let name = callee.strip_prefix('@').ok_or(Error::Invalid)?;
        let index = self.functions.get(name).ok_or(Error::Missing)?;
        let signature = self.signatures.get(*index).ok_or(Error::Missing)?.as_ref().map_err(|&e| e)?;
        if signature.variadic || signature.slots.len() != step.operands.len() {
            return Err(Error::Unsupported);
        }
        Ok(signature.slots.iter().zip(&step.operands).map(|(slot, operand)| {
            Argument { slot, operand }
        }).collect())
    }

    /// A store can come from another initializer. Preserve all competing
    /// writes, including writes seen after the read in textual IR order.
    pub fn initializers(&self, read: usize) -> Option<&[usize]> {
        let Action::Read { cell } = &self.steps.get(read)?.action else { return None };
        self.writes.get(cell).map(Vec::as_slice)
    }
}

pub(super) fn split(s: &str) -> Result<Vec<&str>> {
    if s.len() > 65536 { return Err(Error::Limit); }
    let mut stack = Vec::new();
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => stack.push(')'),
            '[' => stack.push(']'),
            '{' => stack.push('}'),
            '<' => stack.push('>'),
            ')' | ']' | '}' | '>' if stack.pop() != Some(c) => return Err(Error::Invalid),
            '"' => return Err(Error::Unsupported),
            ',' if stack.is_empty() => {
                parts.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        if stack.len() > 48 || parts.len() > 4096 { return Err(Error::Limit); }
    }
    if !stack.is_empty() { return Err(Error::Invalid); }
    if !s.trim().is_empty() { parts.push(s[start..].trim()); }
    Ok(parts)
}

fn align(n: usize, a: usize) -> Result<usize> {
    n.checked_add(a - 1).map(|x| x & !(a - 1)).ok_or(Error::Limit)
}

struct Types<'a> {
    aliases: BTreeMap<&'a str, &'a str>,
    arch: u16,
    left: usize,
}

impl Types<'_> {
    fn layout(&mut self, ty: &str, depth: usize) -> Result<Layout> {
        if depth >= 32 || self.left == 0 { return Err(Error::Limit); }
        self.left -= 1;
        let ty = ty.trim();
        if ty.contains("addrspace(") { return Err(Error::Unsupported); }
        if ty == "ptr" || ty.ends_with('*') {
            return Ok(Layout { size:8, alignment:8, shape:Shape::Pointer });
        }
        if ty.starts_with('%') {
            let body = *self.aliases.get(ty).ok_or(Error::Missing)?;
            return self.layout(body, depth+1);
        }
        if let Some(array) = ty.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let (n, unit) = array.split_once(" x ").ok_or(Error::Invalid)?;
            let count = n.trim().parse::<usize>().map_err(|_| Error::Invalid)?;
            let item = self.layout(unit, depth+1)?;
            return Ok(Layout {
                size:item.size.checked_mul(count).ok_or(Error::Limit)?,
                alignment:item.alignment, shape:Shape::Array(count,Box::new(item)),
            });
        }
        let packed = ty.starts_with("<{");
        let aggregate = if packed {
            ty.strip_prefix('<').and_then(|s| s.strip_suffix('>')).ok_or(Error::Invalid)?
        } else { ty };
        if let Some(body) = aggregate.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            let mut fields = Vec::new();
            let (mut size, mut alignment) = (0usize, 1usize);
            for part in split(body)? {
                let item = self.layout(part, depth+1)?;
                let a = if packed {1} else {item.alignment};
                alignment = alignment.max(a);
                let base = align(size,a)?;
                size = base.checked_add(item.size).ok_or(Error::Limit)?;
                fields.push((base,item));
            }
            return Ok(Layout { size:align(size,alignment)?, alignment, shape:Shape::Record(fields) });
        }
        let size = match ty {
            "i1" | "i8" => 1,
            "i16" | "half" => 2,
            "i32" | "float" => 4,
            "i64" | "double" => 8,
            _ => return Err(Error::Unsupported),
        };
        Ok(Layout {size, alignment:size, shape:Shape::Scalar(ty.to_owned())})
    }

    fn signature(&mut self, f: &Function) -> Result<Signature> {
        let mut slots = Vec::new();
        let mut input = 0;
        let mut hidden = false;
        let mut variadic = false;
        let mut register = (f.convention == "ccc" || f.convention == "cc 0").then_some(0usize);
        let registers = match self.arch {
            62 => &["rdi","rsi","rdx","rcx","r8","r9"][..],
            183 => &["x0","x1","x2","x3","x4","x5","x6","x7"][..],
            243 => &["a0","a1","a2","a3","a4","a5","a6","a7"][..],
            _ => return Err(Error::Architecture),
        };
        for (formal, raw) in split(&f.parameters)?.into_iter().enumerate() {
            if variadic { return Err(Error::Invalid); }
            if raw == "..." { variadic = true; continue; }
            let ty = leading_type(raw)?;
            let attrs = raw[ty.len()..].trim();
            if attrs.split_ascii_whitespace().any(|s| matches!(s,
                "inreg" | "nest" | "swiftself" | "swifterror" | "swiftasync")
                || s.starts_with("addrspace(") || s.starts_with("inalloca(")
                || s.starts_with("preallocated(")) { return Err(Error::Unsupported); }
            let representation = self.layout(ty,0)?;
            let pointer = matches!(representation.shape, Shape::Pointer);
            let mut passing = if pointer { Passing::Address } else { Passing::Value };
            let mut pointee = None;
            if attrs.split_ascii_whitespace().any(|s| matches!(s,"sret"|"byval"|"byref")) {
                return Err(Error::Unsupported);
            }
            for (tag,mode) in [("sret(",Passing::ReturnBuffer),("byval(",Passing::ByVal),("byref(",Passing::Address)] {
                if let Some((prefix,tail)) = attrs.split_once(tag) {
                    if !pointer || pointee.is_some() || (!prefix.is_empty() && !prefix.ends_with(' ')) {
                        return Err(Error::Invalid);
                    }
                    let (body,_) = tail.split_once(')').ok_or(Error::Invalid)?;
                    pointee = Some(self.layout(body,0)?);
                    passing = mode;
                }
            }
            let required_alignment = if let Some((_,after)) = attrs.split_once("align ") {
                let n = after.split_ascii_whitespace().next().and_then(|v|v.parse::<usize>().ok())
                    .filter(|v|v.is_power_of_two()).ok_or(Error::Invalid)?;
                Some(n)
            } else { None };
            let ordinal = if passing == Passing::ReturnBuffer {
                if hidden { return Err(Error::Invalid); }
                hidden = true;
                None
            } else {
                input += 1;
                Some(input-1)
            };
            // Do not guess subsequent registers after an aggregate, floating
            // argument or byval copy needs a second ABI classification pass.
            let integer = matches!(&representation.shape, Shape::Scalar(s) if s.starts_with('i'));
            let location = if passing == Passing::ReturnBuffer && self.arch == 183 {
                (f.convention == "ccc" || f.convention == "cc 0").then_some("x8")
            } else if passing == Passing::ByVal || !(pointer || integer) {
                register = None;
                None
            } else {
                register.and_then(|n| {
                    register = n.checked_add(1);
                    registers.get(n).copied()
                })
            };
            slots.push(Slot { formal, input:ordinal, passing, representation, pointee,
                required_alignment, register:location });
        }
        let mut result = f.result.as_str();
        while let Some((word, tail)) = result.split_once(' ') {
            if !matches!(word, "noundef"|"noalias"|"nonnull"|"signext"|"zeroext") {break;}
            result = tail;
        }
        let direct_result = if result == "void" { None } else {
            if hidden { return Err(Error::Invalid); }
            Some(self.layout(result,0)?)
        };
        Ok(Signature { slots, direct_result, variadic })
    }
}

fn leading_type(raw: &str) -> Result<&str> {
    let mut depth = 0usize;
    for (i,c) in raw.char_indices() {
        match c {
            '[' | '{' | '<' => depth += 1,
            ']' | '}' | '>' => depth = depth.checked_sub(1).ok_or(Error::Invalid)?,
            ' ' | '\t' if depth == 0 => return Ok(&raw[..i]),
            _ => {}
        }
    }
    Ok(raw)
}

fn operand(value: &str) -> Result<&str> {
    value.split_ascii_whitespace().last().filter(|v| !v.is_empty()).ok_or(Error::Invalid)
}

fn cell_of(value: &str, cells: &BTreeMap<String, Cell>) -> Result<Cell> {
    if value.contains("getelementptr") { return Err(Error::Unsupported); }
    let base = operand(value)?;
    if base.starts_with('@') {
        Ok(Cell { global:base.to_owned(), byte_offset:0 })
    } else {
        cells.get(base).cloned().ok_or(Error::Missing)
    }
}

fn gep(types: &mut Types<'_>, expr: &str, cells: &BTreeMap<String, Cell>) -> Result<Cell> {
    let raw = expr.strip_prefix("inbounds ").unwrap_or(expr).trim();
    let args = split(raw.strip_prefix('(').and_then(|s|s.strip_suffix(')')).unwrap_or(raw))?;
    let [ty, base, indices @ ..] = args.as_slice() else { return Err(Error::Invalid) };
    let mut cell = cell_of(base,cells)?;
    let layout = types.layout(ty,0)?;
    let mut item = &layout;
    for (n,index) in indices.iter().take_while(|s|!s.starts_with('!')).enumerate() {
        let i = operand(index)?.parse::<usize>().map_err(|_| Error::Unsupported)?;
        let shift = if n == 0 {
            i.checked_mul(item.size).ok_or(Error::Limit)?
        } else {
            match &item.shape {
                Shape::Array(count, child) if i < *count => {
                    item = child;
                    i.checked_mul(item.size).ok_or(Error::Limit)?
                }
                Shape::Record(fields) => {
                    let (offset,field) = fields.get(i).ok_or(Error::Invalid)?;
                    item = field;
                    *offset
                }
                _ => return Err(Error::Unsupported),
            }
        };
        cell.byte_offset = cell.byte_offset.checked_add(shift).ok_or(Error::Limit)?;
    }
    Ok(cell)
}

impl Analysis {
    fn add(&mut self, step: Step) {
        if let Action::Initialize {cell,..} = &step.action {
            self.writes.entry(cell.clone()).or_default().push(self.steps.len());
        }
        self.steps.push(step);
    }

    // Static pointer arrays and structs are initialization writes even when
    // no store instruction occurs in any function body.
    fn initializer(&mut self, types:&mut Types<'_>, line:&str, span:Range<usize>) -> Result<()> {
        let (global,rhs) = line.split_once(" = ").ok_or(Error::Unsupported)?;
        if global.len() > 1024 { return Err(Error::Limit); }
        let Some((_, data)) = rhs.split_once("constant ").or_else(||rhs.split_once("global ")) else {
            return Err(Error::Unsupported);
        };
        let ty = leading_type(data)?;
        let value = split(data[ty.len()..].trim())?.first().copied().ok_or(Error::Missing)?;
        let layout = types.layout(ty,0)?;
        let mut entries = Vec::new();
        match &layout.shape {
            Shape::Pointer => entries.push((0,value)),
            Shape::Record(fields) => {
                let body = value.strip_prefix('{').and_then(|v|v.strip_suffix('}')).ok_or(Error::Unsupported)?;
                let values = split(body)?;
                if values.len()!=fields.len() { return Err(Error::Invalid); }
                for ((offset,field),v) in fields.iter().zip(values) {
                    if matches!(field.shape,Shape::Pointer) { entries.push((*offset,operand(v)?)); }
                }
            }
            Shape::Array(n,elem) if matches!(elem.shape, Shape::Pointer) => {
                let body = value.strip_prefix('[').and_then(|v|v.strip_suffix(']')).ok_or(Error::Unsupported)?;
                let values = split(body)?;
                if values.len()!=*n { return Err(Error::Invalid); }
                for (i,v) in values.into_iter().enumerate() {
                    entries.push((i*elem.size,operand(v)?));
                }
            }
            _ => return Err(Error::Unsupported),
        }
        for (byte_offset,value) in entries {
            if !value.starts_with('@') && value!="null" { return Err(Error::Unsupported); }
            let cell = Cell {global:global.to_owned(),byte_offset};
            self.add(Step { function:None, span:span.clone(), result:None, operands:vec![value.into()],
                action:Action::Initialize{cell,value:value.into()} });
        }
        Ok(())
    }
}

#[derive(Default)]
struct Frame {
    cells:BTreeMap<String,Cell>,
    reads:BTreeMap<String,usize>,
}

impl Frame {
    fn visit(&mut self, types:&mut Types<'_>, output:&mut Analysis,
        function:usize, line:&str, span:Range<usize>) -> Result<()> {
        let (result,expr) = match line.split_once(" = ") {
            Some((name,rhs)) if name.starts_with('%') => (Some(name.to_owned()),rhs),
            _ => (None,line),
        };
        let mut operands = Vec::new();
        let action = if let Some(expr) = expr.strip_prefix("getelementptr ") {
            self.cells.insert(result.ok_or(Error::Invalid)?,gep(types,expr,&self.cells)?);
            return Ok(());
        } else if let Some(expr) = expr.strip_prefix("store ") {
            let parts = split(expr)?;
            let [value,dest,..] = parts.as_slice() else { return Err(Error::Invalid) };
            let value = operand(value)?.to_owned();
            let cell = address(types,dest,&self.cells)?;
            operands.push(value.clone());
            Action::Initialize {cell,value}
        } else if let Some(expr) = expr.strip_prefix("load ") {
            let parts = split(expr)?;
            let [_,src,..] = parts.as_slice() else { return Err(Error::Invalid) };
            let cell = address(types,src,&self.cells)?;
            self.reads.insert(result.clone().ok_or(Error::Invalid)?,output.steps.len());
            Action::Read{cell}
        } else if let Some((_,call)) = expr.split_once("call ") {
            let (prefix,args) = call.split_once('(').ok_or(Error::Invalid)?;
            let callee = operand(prefix)?;
            let (args,_) = args.rsplit_once(')').ok_or(Error::Invalid)?;
            for arg in split(args)? { operands.push(operand(arg)?.to_owned()); }
            match callee {
                "@malloc" | "@calloc" | "@aligned_alloc" => Action::Allocate,
                "@free" => Action::Release,
                name if name.starts_with('@') => Action::Forward { callee:name.to_owned() },
                name => Action::Indirect {read:*self.reads.get(name).ok_or(Error::Missing)?},
            }
        } else if let Some(value) = expr.strip_prefix("ret ") {
            let parts = split(value)?;
            let value = parts.first().copied().ok_or(Error::Invalid)?;
            if value != "void" { operands.push(operand(value)?.to_owned()); }
            Action::Return
        } else if matches!(expr.split_ascii_whitespace().next(),
            Some("bitcast" | "ptrtoint" | "inttoptr" | "sext" | "zext" | "trunc" | "addrspacecast")) {
            let (from,_) = expr.split_once(" to ").ok_or(Error::Invalid)?;
            let input = operand(from)?;
            if expr.starts_with("bitcast ") {
                let next = result.clone().ok_or(Error::Invalid)?;
                if let Ok(cell) = cell_of(input,&self.cells) { self.cells.insert(next.clone(),cell); }
                if let Some(read) = self.reads.get(input).copied() { self.reads.insert(next,read); }
            }
            operands.push(input.to_owned());
            Action::Convert { preserve:expr.starts_with("bitcast ") }
        } else { return Err(Error::Unsupported); };
        output.add(Step {function:Some(function), span, action,result,operands});
        Ok(())
    }
}

fn address(types:&mut Types<'_>, src:&str, cells:&BTreeMap<String,Cell>) -> Result<Cell> {
    if let Some((_,expr)) = src.split_once("getelementptr ") { gep(types,expr,cells) }
    else { cell_of(src,cells) }
}

/// Reject target layouts that would invalidate the scalar and pointer sizes
/// assumed by this pass. Non-default address spaces are not followed.
fn data_layout(s:&str) -> Result<()> {
    let s = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')).ok_or(Error::Invalid)?;
    let mut parts = s.split('-');
    if parts.next()!=Some("e") {return Err(Error::Unsupported);}
    for part in parts {
        let mut fields = part.split(':');
        match fields.next().ok_or(Error::Invalid)? {
            "p" | "p0" => {
                if fields.next()!=Some("64") || fields.next()!=Some("64") {return Err(Error::Unsupported);}
            }
            "a" => if fields.next()!=Some("0") {return Err(Error::Unsupported);},
            ty @ ("i1"|"i8"|"i16"|"i32"|"i64"|"f16"|"f32"|"f64") => {
                let bits = if ty=="i1" {"8"} else {&ty[1..]};
                if fields.next()!=Some(bits) {return Err(Error::Unsupported);}
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct Ownership {
    /// Static use sites of a possible allocation, not a proven lifetime.
    pub forwarded: Vec<usize>,
    pub releases: Vec<usize>,
    pub escaped: Vec<usize>,
}

impl Analysis {
    /// Preserve SSA ownership evidence without inferring transfer from a
    /// wrapper invocation or from a matching pointer width.
    pub fn ownership(&self, allocation:usize) -> Option<Ownership> {
        let step = self.steps.get(allocation)?;
        if !matches!(step.action,Action::Allocate) {return None;}
        let mut names = BTreeSet::from([step.result.as_deref()?]);
        let mut uses = Ownership::default();
        for (index,s) in self.steps.iter().enumerate().skip(allocation+1) {
            if s.function!=step.function {break;}
            if !s.operands.iter().any(|v|names.contains(v.as_str())) {continue;}
            match s.action {
                Action::Convert { preserve:true } => {
                    let line = s.result.as_deref()?;
                    names.insert(line);
                }
                Action::Release => uses.releases.push(index),
                Action::Forward{..}|Action::Indirect{..} => uses.forwarded.push(index),
                Action::Return|Action::Initialize{..} => uses.escaped.push(index),
                _ => {}
            }
        }
        Some(uses)
    }
}

impl Inventory {
    /// Decode an active IR module. Unknown signatures and instruction spans
    /// stay visible as gaps and never authorize a full ABI match.
    pub fn abi(&self, module:Id, objects:&BTreeMap<Id,Vec<u8>>) -> Result<Analysis> {
        if !self.modules.contains_key(&module) {return Err(Error::Missing);}
        let bytes = object(objects,module)?;
        let functions = ir(module,bytes,&self.triple)?;
        let text = std::str::from_utf8(bytes).map_err(|_|Error::Invalid)?;
        let mut types = Types { aliases:BTreeMap::new(), arch:machine(&self.triple)?, left:100_000 };
        let mut layout = None;
        for line in text.lines() {
            if let Some(raw) = line.strip_prefix("target datalayout = ") {
                if layout.replace(raw).is_some() {return Err(Error::Invalid);}
            }
            if let Some((name,body)) = line.split_once(" = type ") {
                if name.starts_with('%') && types.aliases.insert(name,body).is_some() {
                    return Err(Error::Invalid);
                }
            }
        }
        data_layout(layout.ok_or(Error::Missing)?)?;
        let mut output = Analysis {
            target:self.target, module, signatures:functions.iter().map(|f|types.signature(f)).collect(),
            functions:functions.iter().enumerate().map(|(index,f)|(f.symbol.clone(),index)).collect(),
            steps:Vec::new(), writes:BTreeMap::new(), unresolved:Vec::new(),
        };
        if output.functions.len() != functions.len() {return Err(Error::Invalid);}
        let mut current = None;
        let mut frame = Frame::default();
        let mut start = 0;
        for raw in text.split_inclusive('\n') {
            let span = start..start+raw.trim_end().len();
            start += raw.len();
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('!') {continue;}
            if line.starts_with("define ") {
                frame = Frame::default();
                current = Some(functions.binary_search_by_key(&span.start,|f|f.span.start).map_err(|_|Error::Invalid)?);
                continue;
            }
            if line == "}" { current = None; continue; }
            if line.len()>65536 || output.steps.len()+output.unresolved.len()>=200_000 {
                return Err(Error::Limit);
            }
            let status = if let Some(index) = current {
                let line = line.split(';').next().unwrap_or_default().trim();
                if line.ends_with(':') {continue;}
                frame.visit(&mut types,&mut output,index,line,span.clone())
            } else if line.starts_with('@') {
                output.initializer(&mut types,line,span.clone())
            } else {continue;};
            if status.is_err() {output.unresolved.push(span);}
        }
        if current.is_some() {return Err(Error::Invalid);}
        Ok(output)
    }
}
