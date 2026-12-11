//! Writes sprig-capi's C header from its Rust sources, so the two can't drift: `include/sprig.h` is what
//! [`header`] makes of `src/lib.rs` and the modules it declares, in order.
//!
//! What it takes from each file, in source order:
//!
//! - its `//!` docs, as a comment heading its section;
//! - `pub const NAME: T = expr;` as `#define NAME expr`, for integer constants made of literals, shifts, bitwise
//!   or, `T::MAX` and earlier constants;
//! - `pub type X = T;` as a typedef;
//! - a `#[repr(C)] pub struct` as a C struct with the same fields, and any other `pub struct` as an opaque one;
//! - `const _: () = assert!(size_of::<T>() == N);` as a static assertion in C and C++;
//! - every `#[unsafe(no_mangle)] pub extern "C" fn` as a prototype;
//! - the `///` docs of each, as comments, with rustdoc's links turned into plain code spans.
//!
//! Anything else (private items, impls, statics, other assertions) is Rust's alone. A type it doesn't know how to
//! write in C is an error, not a guess.

pub mod shaders;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use proc_macro2::TokenStream;
use quote::ToTokens;
use syn::{
    Attribute, BinOp, Expr, ExprLit, Fields, FnArg, GenericArgument, Item, Lit, Meta, Pat, PathArguments, ReturnType,
    Type, Visibility,
};

/// The paint shader's math, as HLSL.
const PAINT: &str = "Sprig's paint shader, its math: written by sprig-capi-gen from crates/sprig-render/src/paint.wgsl
with naga. Don't edit it: change the WGSL and run `cargo run -p sprig-capi-gen`.

It's the math the wgpu renderer runs, so the two can't drift. It compiles as HLSL 2018 and 2021 (dxc) and as
Slang. It reads records only through the sprig_* functions it declares, which the bindings define:
sprig_paint_bindings.hlsl binds them as the wgpu renderer does, and an engine that binds its own way writes its
own. Enter it through sprig_vertex and sprig_fragment. sprig.h's \"The paint pipeline\" says what the records hold.";

/// The effect shader's math, as HLSL.
const FX: &str = "Sprig's effect shader, its math: written by sprig-capi-gen from crates/sprig-fx/src/fx.wgsl with
naga. Don't edit it: change the WGSL and run `cargo run -p sprig-capi-gen`.

It's the math the wgpu renderer runs, so the two can't drift. It compiles as HLSL 2018 and 2021 (dxc) and as
Slang. It reads its uniform through sprig_fx_globals, which the binding defines (sprig_fx_bindings.hlsl binds it
as the wgpu renderer does). Enter it through sprig_fx_vertex and sprig_fx_fragment.";

/// What sprig-capi-gen writes for the crate at `crate_dir` (crates/sprig-capi): each file's path and contents,
/// the header first.
pub fn outputs(crate_dir: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let read = |p: &str| {
        let path = crate_dir.join("..").join(p);
        std::fs::read_to_string(&path)
            .map(|s| s.replace("\r\n", "\n"))
            .map_err(|e| format!("can't read {}: {e}", path.display()))
    };
    let header = header(&crate_dir.join("src"))?;
    let paint = shaders::core_hlsl(
        &read("sprig-render/src/paint.wgsl")?,
        &read("sprig-render/src/paint_wgpu.wgsl")?,
        PAINT,
        "SPRIG_PAINT_HLSL",
    )?;
    let fx = shaders::core_hlsl(
        &read("sprig-fx/src/fx.wgsl")?,
        &read("sprig-fx/src/fx_wgpu.wgsl")?,
        FX,
        "SPRIG_FX_HLSL",
    )?;
    let shaders = crate_dir.join("shaders");
    Ok(vec![
        (crate_dir.join("include").join("sprig.h"), header),
        (shaders.join("sprig_paint.hlsl"), paint),
        (shaders.join("sprig_fx.hlsl"), fx),
    ])
}

/// The header for the crate whose sources are in `src`: its `lib.rs` and the modules it declares in files beside
/// it.
pub fn header(src: &Path) -> Result<String, String> {
    let lib = parse(&src.join("lib.rs"))?;
    let mut h = Header::default();
    h.preamble(&docs(&lib.attrs));
    h.items("lib", &lib.items)?;
    for item in &lib.items {
        if let Item::Mod(m) = item
            && m.content.is_none()
            && matches!(m.vis, Visibility::Public(_))
        {
            let name = m.ident.to_string();
            let file = parse(&src.join(format!("{name}.rs")))?;
            h.section(&name, &docs(&file.attrs));
            h.items(&name, &file.items)?;
        }
    }
    Ok(h.finish())
}

fn parse(path: &Path) -> Result<syn::File, String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    syn::parse_file(&source).map_err(|e| format!("can't parse {}: {e}", path.display()))
}

/// The header as it's written.
#[derive(Default)]
struct Header {
    out: String,
    /// The C names of the types written so far: what a later declaration may use.
    types: HashSet<String>,
    /// The integer type of each typedef of one, for the constants declared with it.
    integers: Vec<(String, String)>,
    /// The constants written so far.
    consts: HashSet<String>,
}

const TOP: &str = "\
// sprig.h: Sprig's C API.
//
// Generated by sprig-capi-gen from crates/sprig-capi/src. Don't edit it by hand: change the Rust sources and run
// `cargo run -p sprig-capi-gen` (CI fails when this file isn't what that writes).
//";

const OPEN: &str = "
#ifndef SPRIG_H
#define SPRIG_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// A compile-time check of the records' layouts, in C and C++.
#if defined(__cplusplus)
#define SPRIG_STATIC_ASSERT(cond, name) static_assert(cond, #name)
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
#define SPRIG_STATIC_ASSERT(cond, name) _Static_assert(cond, #name)
#else
#define SPRIG_STATIC_ASSERT(cond, name) typedef char sprig_static_assert_##name[(cond) ? 1 : -1]
#endif

#ifdef __cplusplus
extern \"C\" {
#endif
";

const CLOSE: &str = "
#ifdef __cplusplus
}
#endif

#endif // SPRIG_H
";

impl Header {
    fn preamble(&mut self, docs: &[String]) {
        self.out.push_str(TOP);
        self.out.push('\n');
        comment(&mut self.out, "", docs);
        self.out.push_str(OPEN);
    }

    fn section(&mut self, name: &str, docs: &[String]) {
        let rule = "-".repeat(116 - name.len());
        let _ = write!(self.out, "\n// {name} {rule}\n");
        if !docs.is_empty() {
            self.out.push_str("//\n");
            comment(&mut self.out, "", docs);
        }
    }

    fn finish(mut self) -> String {
        self.out.push_str(CLOSE);
        self.out
    }

    fn items(&mut self, file: &str, items: &[Item]) -> Result<(), String> {
        for item in items {
            self.item(item).map_err(|e| format!("{file}.rs: {e}"))?;
        }
        Ok(())
    }

    fn item(&mut self, item: &Item) -> Result<(), String> {
        match item {
            Item::Const(c) if c.ident == "_" => self.assertion(&c.expr),
            Item::Const(c) if public(&c.vis) => {
                let name = c.ident.to_string();
                let value = match float_literal(&c.ty, &c.expr) {
                    Some(f) => f,
                    None => {
                        let ty = self.integer_type(&c.ty)?;
                        self.c_expr(&c.expr, &ty)?
                    }
                };
                self.gap();
                comment(&mut self.out, "", &docs(&c.attrs));
                let _ = writeln!(self.out, "#define {name} {value}");
                self.consts.insert(name);
                Ok(())
            }
            Item::Type(t) if public(&t.vis) => {
                let name = t.ident.to_string();
                if let Some(declaration) = self.callback_declaration(&t.ty, &name)? {
                    self.gap();
                    comment(&mut self.out, "", &docs(&t.attrs));
                    let _ = writeln!(self.out, "typedef {declaration};");
                    self.types.insert(name);
                    return Ok(());
                }
                let c = self.c_type(&t.ty)?;
                if let Some(int) = integer(&t.ty) {
                    self.integers.push((name.clone(), int.to_string()));
                }
                self.gap();
                comment(&mut self.out, "", &docs(&t.attrs));
                let _ = writeln!(self.out, "typedef {};", declare(&c, &name));
                self.types.insert(name);
                Ok(())
            }
            Item::Struct(s) if public(&s.vis) => {
                let name = s.ident.to_string();
                self.gap();
                comment(&mut self.out, "", &docs(&s.attrs));
                if !repr_c(&s.attrs) {
                    let _ = writeln!(self.out, "typedef struct {name} {name};");
                    self.types.insert(name);
                    return Ok(());
                }
                let Fields::Named(fields) = &s.fields else {
                    return Err(format!("{name} is repr(C) without named fields"));
                };
                let mut body = String::new();
                for f in &fields.named {
                    let field = f.ident.as_ref().map(ToString::to_string).unwrap_or_default();
                    if !public(&f.vis) {
                        return Err(format!("{name}::{field} isn't pub: C sees every field"));
                    }
                    let c = self.c_type(&f.ty).map_err(|e| format!("{name}::{field}: {e}"))?;
                    comment(&mut body, "    ", &docs(&f.attrs));
                    let _ = writeln!(body, "    {};", declare(&c, &field));
                }
                let _ = write!(self.out, "typedef struct {name} {{\n{body}}} {name};\n");
                self.types.insert(name);
                Ok(())
            }
            Item::Fn(f) if exported(&f.attrs) => {
                let name = f.sig.ident.to_string();
                if !public(&f.vis) {
                    return Err(format!("{name} is no_mangle but not pub"));
                }
                let abi = f.sig.abi.as_ref().and_then(|a| a.name.as_ref()).map(syn::LitStr::value);
                if abi.as_deref() != Some("C") {
                    return Err(format!("{name} is no_mangle but not extern \"C\""));
                }
                let ret = match &f.sig.output {
                    ReturnType::Default => "void".to_string(),
                    ReturnType::Type(_, ty) => {
                        let c = self.c_type(ty).map_err(|e| format!("{name}'s return: {e}"))?;
                        if c.array.is_some() {
                            return Err(format!("{name} returns an array"));
                        }
                        c.base
                    }
                };
                let mut params = Vec::new();
                for arg in &f.sig.inputs {
                    let FnArg::Typed(arg) = arg else {
                        return Err(format!("{name} takes self"));
                    };
                    let Pat::Ident(p) = &*arg.pat else {
                        return Err(format!("{name} has a parameter that isn't a plain name"));
                    };
                    let c = self.c_type(&arg.ty).map_err(|e| format!("{name}({}): {e}", p.ident))?;
                    params.push(declare(&c, &p.ident.to_string()));
                }
                self.gap();
                comment(&mut self.out, "", &docs(&f.attrs));
                let head = if ret.ends_with('*') {
                    format!("{ret}{name}(")
                } else {
                    format!("{ret} {name}(")
                };
                let one_line = format!(
                    "{head}{});",
                    if params.is_empty() {
                        "void".to_string()
                    } else {
                        params.join(", ")
                    }
                );
                if one_line.len() <= 120 {
                    self.out.push_str(&one_line);
                } else {
                    self.out.push_str(&head);
                    for (i, p) in params.iter().enumerate() {
                        let end = if i + 1 == params.len() { ");" } else { "," };
                        let _ = write!(self.out, "\n    {p}{end}");
                    }
                }
                self.out.push('\n');
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A blank line between declarations.
    fn gap(&mut self) {
        if !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    /// `assert!(size_of::<T>() == N)` as a static assertion; any other assertion is Rust's alone.
    fn assertion(&mut self, expr: &Expr) -> Result<(), String> {
        let Expr::Macro(m) = expr else { return Ok(()) };
        if !m.mac.path.is_ident("assert") {
            return Ok(());
        }
        let Ok(Expr::Binary(b)) = syn::parse2::<Expr>(m.mac.tokens.clone()) else {
            return Ok(());
        };
        let (BinOp::Eq(_), Expr::Call(call), Expr::Lit(ExprLit { lit: Lit::Int(n), .. })) =
            (&b.op, &*b.left, &*b.right)
        else {
            return Ok(());
        };
        let Expr::Path(f) = &*call.func else { return Ok(()) };
        let Some(last) = f.path.segments.last() else {
            return Ok(());
        };
        if last.ident != "size_of" || !call.args.is_empty() {
            return Ok(());
        }
        let PathArguments::AngleBracketed(args) = &last.arguments else {
            return Ok(());
        };
        let Some(GenericArgument::Type(Type::Path(t))) = args.args.first() else {
            return Ok(());
        };
        let Some(ty) = t.path.get_ident().map(ToString::to_string) else {
            return Ok(());
        };
        if !self.types.contains(&ty) {
            return Ok(());
        }
        if !self.out.ends_with("_bytes);\n") {
            self.out.push('\n');
        }
        let _ = writeln!(
            self.out,
            "SPRIG_STATIC_ASSERT(sizeof({ty}) == {}, {ty}_is_{}_bytes);",
            n.base10_digits(),
            n.base10_digits()
        );
        Ok(())
    }

    /// The Rust integer type a constant of type `ty` has, through a typedef.
    fn integer_type(&self, ty: &Type) -> Result<String, String> {
        if let Some(int) = integer(ty) {
            return Ok(int.to_string());
        }
        let name = path_ident(ty).unwrap_or_default();
        self.integers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, int)| int.clone())
            .ok_or_else(|| format!("a constant of type {} isn't an integer", tokens(ty)))
    }

    /// An integer constant's expression in C, its literals typed as `ty`.
    fn c_expr(&self, e: &Expr, ty: &str) -> Result<String, String> {
        let suffix = match ty {
            "u8" | "u16" | "u32" => "u",
            "u64" | "usize" => "ull",
            _ => "",
        };
        Ok(match e {
            Expr::Lit(ExprLit { lit: Lit::Int(n), .. }) => {
                let text = n.to_string();
                let digits = text.strip_suffix(n.suffix()).unwrap_or(&text).replace('_', "");
                if ty == "usize" {
                    format!("((size_t){digits}{suffix})")
                } else {
                    format!("{digits}{suffix}")
                }
            }
            Expr::Paren(p) => self.c_expr(&p.expr, ty)?,
            Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => format!("-{}", self.c_expr(&u.expr, ty)?),
            Expr::Binary(b) => {
                let op = match b.op {
                    BinOp::Shl(_) => "<<",
                    BinOp::Shr(_) => ">>",
                    BinOp::BitOr(_) => "|",
                    BinOp::BitAnd(_) => "&",
                    BinOp::Add(_) => "+",
                    BinOp::Sub(_) => "-",
                    BinOp::Mul(_) => "*",
                    _ => return Err(format!("can't write {} in C", tokens(e))),
                };
                let left = self.c_expr(&b.left, ty)?;
                // A shift's count needn't be typed.
                let right = match (&b.op, &*b.right) {
                    (BinOp::Shl(_) | BinOp::Shr(_), Expr::Lit(ExprLit { lit: Lit::Int(n), .. })) => {
                        n.base10_digits().to_string()
                    }
                    _ => self.c_expr(&b.right, ty)?,
                };
                format!("({left} {op} {right})")
            }
            Expr::Path(p) => {
                let path: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
                match path.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                    ["u32", "MAX"] => "0xffffffffu".to_string(),
                    ["u64", "MAX"] => "0xffffffffffffffffull".to_string(),
                    ["usize", "MAX"] => "SIZE_MAX".to_string(),
                    [name] if self.consts.contains(name) => name.to_string(),
                    _ => return Err(format!("{} isn't a constant the header has", tokens(e))),
                }
            }
            _ => return Err(format!("can't write {} in C", tokens(e))),
        })
    }

    /// Nullable C callback aliases. Rust guarantees `Option<extern fn>` uses a null function pointer for None.
    fn callback_declaration(&self, ty: &Type, name: &str) -> Result<Option<String>, String> {
        let Type::Path(path) = ty else { return Ok(None) };
        let Some(segment) = path.path.segments.last().filter(|s| s.ident == "Option") else {
            return Ok(None);
        };
        let PathArguments::AngleBracketed(args) = &segment.arguments else {
            return Ok(None);
        };
        let Some(GenericArgument::Type(Type::BareFn(f))) = args.args.first() else {
            return Ok(None);
        };
        if f.abi
            .as_ref()
            .and_then(|a| a.name.as_ref())
            .map(syn::LitStr::value)
            .as_deref()
            != Some("C")
            || f.variadic.is_some()
            || f.lifetimes.is_some()
            || args.args.len() != 1
        {
            return Err(format!("{name} must be a non-variadic extern C callback"));
        }
        let ret = match &f.output {
            ReturnType::Default => "void".to_owned(),
            ReturnType::Type(_, ty) => {
                let c = self.c_type(ty)?;
                if c.array.is_some() {
                    return Err(format!("{name} returns an array"));
                }
                c.base
            }
        };
        let mut params = Vec::new();
        for (i, arg) in f.inputs.iter().enumerate() {
            let arg_name = arg
                .name
                .as_ref()
                .map_or_else(|| format!("arg{i}"), |(n, _)| n.to_string());
            params.push(declare(&self.c_type(&arg.ty)?, &arg_name));
        }
        Ok(Some(format!(
            "{ret} (*{name})({})",
            if params.is_empty() {
                "void".to_owned()
            } else {
                params.join(", ")
            }
        )))
    }

    /// A Rust type in C.
    fn c_type(&self, ty: &Type) -> Result<CType, String> {
        match ty {
            Type::Path(p) => {
                let Some(last) = p.path.segments.last() else {
                    return Err("an empty path".to_string());
                };
                let name = last.ident.to_string();
                let c = match name.as_str() {
                    "u8" => "uint8_t",
                    "u16" => "uint16_t",
                    "u32" => "uint32_t",
                    "u64" => "uint64_t",
                    "i8" => "int8_t",
                    "i16" => "int16_t",
                    "i32" => "int32_t",
                    "i64" => "int64_t",
                    "usize" => "size_t",
                    "isize" => "ptrdiff_t",
                    "f32" => "float",
                    "f64" => "double",
                    "bool" => "bool",
                    "c_char" => "char",
                    "c_void" => "void",
                    other if self.types.contains(other) => other,
                    other => return Err(format!("{other} isn't a type the header has (yet)")),
                };
                Ok(CType {
                    base: c.to_string(),
                    array: None,
                })
            }
            Type::Ptr(p) => {
                let inner = self.c_type(&p.elem)?;
                if inner.array.is_some() {
                    return Err("a pointer to an array".to_string());
                }
                let base = match (p.const_token.is_some(), inner.base.ends_with('*')) {
                    (true, false) => format!("const {} *", inner.base),
                    (true, true) => format!("{} const *", inner.base.trim_end()),
                    (false, false) => format!("{} *", inner.base),
                    (false, true) => format!("{}*", inner.base),
                };
                Ok(CType { base, array: None })
            }
            Type::Array(a) => {
                let inner = self.c_type(&a.elem)?;
                let len = match &a.len {
                    Expr::Lit(ExprLit { lit: Lit::Int(n), .. }) => n.base10_digits().to_string(),
                    Expr::Path(p) if p.path.get_ident().is_some_and(|i| self.consts.contains(&i.to_string())) => {
                        tokens(&a.len)
                    }
                    other => return Err(format!("an array of length {}", tokens(other))),
                };
                let array = format!("[{len}]{}", inner.array.unwrap_or_default());
                Ok(CType {
                    base: inner.base,
                    array: Some(array),
                })
            }
            Type::Tuple(t) if t.elems.is_empty() => Ok(CType {
                base: "void".to_string(),
                array: None,
            }),
            Type::Paren(p) => self.c_type(&p.elem),
            other => Err(format!("can't write {} in C", tokens(other))),
        }
    }
}

/// A type in C: its base, and its array dimensions, written after the name.
struct CType {
    base: String,
    array: Option<String>,
}

/// `name` declared with type `c`.
fn declare(c: &CType, name: &str) -> String {
    let array = c.array.as_deref().unwrap_or("");
    if c.base.ends_with('*') {
        format!("{}{name}{array}", c.base)
    } else {
        format!("{} {name}{array}", c.base)
    }
}

fn tokens(t: &impl ToTokens) -> String {
    let stream: TokenStream = t.to_token_stream();
    stream.to_string()
}

fn public(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

/// The Rust integer type `ty` names, if it's one.
fn integer(ty: &Type) -> Option<&'static str> {
    const INTS: [&str; 10] = ["u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize"];
    let name = path_ident(ty)?;
    INTS.into_iter().find(|i| *i == name)
}

fn path_ident(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(p) => p.path.get_ident().map(ToString::to_string),
        _ => None,
    }
}

fn repr_c(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .any(|a| a.path().is_ident("repr") && a.parse_args::<syn::Ident>().is_ok_and(|i| i == "C"))
}

/// Whether the attributes export a function: `#[unsafe(no_mangle)]`.
fn exported(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| match &a.meta {
        Meta::List(l) if l.path.is_ident("unsafe") => l.tokens.to_string() == "no_mangle",
        Meta::Path(p) => p.is_ident("no_mangle"),
        _ => false,
    })
}

/// The doc comment's lines, each without the space after `///`.
fn docs(attrs: &[Attribute]) -> Vec<String> {
    let mut lines = Vec::new();
    for a in attrs {
        if !a.path().is_ident("doc") {
            continue;
        }
        let Meta::NameValue(nv) = &a.meta else { continue };
        let Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) = &nv.value else {
            continue;
        };
        for line in s.value().split('\n') {
            lines.push(line.strip_prefix(' ').unwrap_or(line).to_string());
        }
    }
    lines
}

/// Writes doc lines as a C comment, indented by `indent`, rustdoc's markup made plain: links become their text,
/// headings end in a colon, code blocks are indented and kept as they are.
fn comment(out: &mut String, indent: &str, lines: &[String]) {
    let mut code = false;
    let mut heading = false;
    for line in lines {
        let trimmed = line.trim_start();
        if std::mem::take(&mut heading) && trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("```") {
            code = !code;
            continue;
        }
        let text = if code {
            format!("    {line}")
        } else {
            match trimmed.strip_prefix("# ") {
                Some(title) if !trimmed.starts_with("#[") => {
                    heading = true;
                    format!("{title}:")
                }
                _ => plain(line),
            }
        };
        if text.is_empty() {
            let _ = writeln!(out, "{indent}//");
        } else {
            let _ = writeln!(out, "{indent}// {text}");
        }
    }
}

/// A line of rustdoc with its links made plain: ``[`x`](path)`` and ``[`x`]`` become `` `x` ``, `[text](url)`
/// becomes `text (url)` for a web link and `text` for a path.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let text = &after[..close];
        let mut tail = &after[close + 1..];
        let mut target = None;
        if let Some(t) = tail.strip_prefix('(')
            && let Some(end) = t.find(')')
        {
            target = Some(&t[..end]);
            tail = &t[end + 1..];
        }
        let is_link = target.is_some() || (text.starts_with('`') && text.ends_with('`') && text.len() > 1);
        if !is_link {
            // Not a link: an index (`[t - 1]`) or a bracket in prose.
            out.push('[');
            rest = after;
            continue;
        }
        out.push_str(text);
        if let Some(url) = target.filter(|t| t.contains("://")) {
            let _ = write!(out, " ({url})");
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// The functions a header declares, by name, in order: for a report or a check.
pub fn functions(header: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in header.lines() {
        if line.starts_with("//") || line.starts_with('#') || line.starts_with(' ') || line.starts_with("typedef") {
            continue;
        }
        if let Some(open) = line.find('(') {
            let name = line[..open].rsplit([' ', '*']).next().unwrap_or("");
            if name.starts_with("sprig_") {
                names.push(name.to_string());
            }
        }
    }
    names
}

/// An `f32` constant's C value, when it's a float literal: `40.0` is `40.0f`.
fn float_literal(ty: &Type, expr: &Expr) -> Option<String> {
    if path_ident(ty)? != "f32" {
        return None;
    }
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Float(f), .. }) => Some(format!("{}f", f.base10_digits())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_become_code_spans() {
        assert_eq!(plain("see [`Foo`](crate::Foo) and [`bar`]."), "see `Foo` and `bar`.");
        assert_eq!(plain("[docs](https://example.com/x)"), "docs (https://example.com/x)");
        assert_eq!(plain("`targets()[t - 1]` stays"), "`targets()[t - 1]` stays");
    }

    #[test]
    fn types_and_constants_are_written_in_c() {
        let file: syn::File = syn::parse_quote! {
            /// A number.
            pub type Thing = u32;
            pub const A: Thing = 1 << 16;
            pub const B: usize = usize::MAX;
            pub const C: u64 = 0x10;
            #[repr(C)]
            pub struct Rec { pub a: [f32; 4], pub p: *const u8, pub q: *mut *const c_char }
            pub struct Opaque { x: u32 }
            const _: () = assert!(size_of::<Rec>() == 32);
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn sprig_go(o: *mut Opaque, n: Thing) -> *const Rec { todo!() }
        };
        let mut h = Header::default();
        h.items("test", &file.items).expect("writes");
        let out = h.out;
        assert!(out.contains("// A number.\ntypedef uint32_t Thing;"), "{out}");
        assert!(out.contains("#define A (1u << 16)"), "{out}");
        assert!(out.contains("#define B SIZE_MAX"), "{out}");
        assert!(out.contains("#define C 0x10ull"), "{out}");
        assert!(
            out.contains("    float a[4];\n    const uint8_t *p;\n    const char **q;"),
            "{out}"
        );
        assert!(out.contains("typedef struct Opaque Opaque;"), "{out}");
        assert!(
            out.contains("SPRIG_STATIC_ASSERT(sizeof(Rec) == 32, Rec_is_32_bytes);"),
            "{out}"
        );
        assert!(out.contains("const Rec *sprig_go(Opaque *o, Thing n);"), "{out}");
        assert_eq!(functions(&out), ["sprig_go"]);
    }

    #[test]
    fn unknown_types_are_errors() {
        let file: syn::File = syn::parse_quote! {
            #[unsafe(no_mangle)]
            pub extern "C" fn sprig_bad(v: Vec<u8>) {}
        };
        let mut h = Header::default();
        assert!(h.items("test", &file.items).is_err());
    }

    #[test]
    fn nullable_callbacks_are_c_function_pointer_typedefs() {
        let file: syn::File = syn::parse_quote! {
            pub struct Ui { hidden: u8 }
            pub type Build = Option<unsafe extern "C" fn(ui: *mut Ui, row: usize, data: *mut c_void)>;
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn sprig_build(build: Build) {}
        };
        let mut h = Header::default();
        h.items("test", &file.items).unwrap();
        assert!(h.out.contains("typedef void (*Build)(Ui *ui, size_t row, void *data);"));
        assert!(h.out.contains("void sprig_build(Build build);"));
        let bad: syn::File = syn::parse_quote! { pub type RustFn = Option<fn()>; };
        assert!(Header::default().items("test", &bad.items).is_err());
    }
}
