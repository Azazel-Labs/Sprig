//! The `ui!` macro of `sprig-widgets`, and `css!`: use them from there (`sprig_widgets::ui!`, `sprig::css!`),
//! which tells `ui!` where the crate is.
//!
//! It turns markup-like Rust into the calls that build a tree of widgets, checking at compile time what it can:
//! that each widget is one there is and has the arguments it takes, that each plain element is an HTML element,
//! that elements that hold nothing are given nothing, and that no handler is written as an `on...` attribute.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::ext::IdentExt as _;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Ident, LitStr, Token, braced, bracketed, parenthesized};

mod css;

/// A style sheet written as CSS, checked as it compiles: `css! { .quest { display: flex; gap: 10px } }` is the
/// sheet's text, a `&'static str` for [`Document::set_stylesheet`](https://docs.rs/sprig-document).
///
/// Write CSS as in a `.css` file, with Rust comments (`//` and `/* */`) between the rules. A property Sprig
/// doesn't know, a value it can't read or a selector it refuses is a compile error on the token it starts at, with
/// the fix when Sprig knows one, where a string would only show up as a diagnostic at run time:
///
/// ```ignore
/// doc.set_stylesheet("app.css", sprig::css! {
///     // The accent the theme's widgets use.
///     body.sp-root { --sp-accent: #ff8a3d; background: linear-gradient(160deg, #2a1d14, #120d0a) }
///     .gold { color: #ffd166; font-weight: 700 }
///     .quest:hover { background: rgba(255, 255, 255, 0.08); transition: background-color 0.3s }
/// });
/// ```
///
/// Rust reads the CSS as its own tokens first, which costs two things: strings take double quotes (`"Inter"`,
/// not `'Inter'`), and a color whose digits Rust reads as a broken number (a digit, then an `e` and a letter, as
/// in `#3ecf8e`) is written as a string after its `#`, with a space, which Rust 2024 asks for:
/// `# "3ecf8e"`.
///
/// ```
/// # use sprig_widgets_macros as sprig;
/// let sheet: &str = sprig::css! { .a { color: # "3ecf8e"; margin: 0 auto } };
/// assert_eq!(sheet, ".a { color: #3ecf8e; margin: 0 auto }");
/// ```
///
/// ```compile_fail
/// # use sprig_widgets_macros as sprig;
/// // error: unknown property `colour`
/// let sheet: &str = sprig::css! { .a { colour: red } };
/// ```
#[proc_macro]
pub fn css(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    css::expand(input)
}

/// Builds a tree of widgets: see `sprig_widgets::ui!`.
#[proc_macro]
pub fn ui(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    match syn::parse::<Input>(input) {
        Ok(input) => input.expand().into(),
        Err(e) => e.to_compile_error().into(),
    }
}

/// `$crate; ui, doc, parent; [vars] items`
struct Input {
    krate: TokenStream,
    ui: Expr,
    doc: Expr,
    parent: Expr,
    vars: BTreeSet<String>,
    items: Vec<Named>,
}

/// An item, perhaps named (`name @ item`) so later items can use what it made.
struct Named {
    name: Option<Ident>,
    item: Item,
}

enum Item {
    Text(LitStr),
    If {
        cond: Expr,
        body: Vec<Named>,
    },
    For {
        item: Ident,
        items: Expr,
        key: Expr,
        body: Vec<Named>,
    },
    Widget {
        name: Ident,
        args: Vec<Expr>,
        body: Option<Vec<Named>>,
        handler: Option<Expr>,
    },
    Element {
        tag: Ident,
        classes: Vec<String>,
        attrs: Vec<Attr>,
        body: Option<Vec<Named>>,
        handler: Option<Expr>,
    },
}

struct Attr {
    name: String,
    span: Span,
    value: AttrValue,
}

enum AttrValue {
    /// Written into the element's markup.
    Static(LitStr),
    /// Kept what the expression shows.
    Bound(Expr),
    /// `class:name = {on}`: the class while `on` is true.
    Class(Expr),
}

/// What each widget takes: its arguments, whether it holds children, and whether it takes a handler.
struct Spec {
    name: &'static str,
    args: &'static [&'static str],
    /// Takes as many arguments as it's given past these (text's format arguments).
    more: bool,
    body: bool,
    handler: bool,
}

const WIDGETS: &[Spec] = &[
    Spec {
        name: "text",
        args: &["format or value"],
        more: true,
        body: false,
        handler: false,
    },
    Spec {
        name: "label",
        args: &["text"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "button",
        args: &["label"],
        more: false,
        body: false,
        handler: true,
    },
    Spec {
        name: "checkbox",
        args: &["label", "value"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "radio",
        args: &["label", "value", "this"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "slider",
        args: &["label", "value", "range"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "progress",
        args: &["fraction"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "field",
        args: &["label", "value"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "plot",
        args: &["label", "values"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "html",
        args: &["markup"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "separator",
        args: &[],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "space",
        args: &[],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "row",
        args: &[],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "group",
        args: &[],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "grid",
        args: &[],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "window",
        args: &["title"],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "collapse",
        args: &["label", "open"],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "tree",
        args: &["label", "open"],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "toggle",
        args: &["label", "value"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "drag",
        args: &["label", "value", "spec"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "drag_int",
        args: &["label", "value", "spec"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "vec2",
        args: &["label", "value", "spec"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "vec3",
        args: &["label", "value", "spec"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "vec4",
        args: &["label", "value", "spec"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "combo",
        args: &["label", "value", "items"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "color",
        args: &["label", "value"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "color3",
        args: &["label", "value"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "list_box",
        args: &["label", "value", "items"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "list_box_multi",
        args: &["label", "value", "items"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "search",
        args: &["hint", "value"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "tabs",
        args: &["labels", "value"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "app",
        args: &[],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "toolbar",
        args: &[],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "tool",
        args: &["label", "on"],
        more: false,
        body: false,
        handler: true,
    },
    Spec {
        name: "tool_separator",
        args: &[],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "status_bar",
        args: &[],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "panel",
        args: &["title"],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "menu_bar",
        args: &[],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "menu",
        args: &["label"],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "menu_item",
        args: &["label", "shortcut"],
        more: false,
        body: false,
        handler: true,
    },
    Spec {
        name: "menu_check",
        args: &["label", "shortcut", "value"],
        more: false,
        body: false,
        handler: false,
    },
    Spec {
        name: "props",
        args: &[],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "prop",
        args: &["name"],
        more: false,
        body: true,
        handler: false,
    },
    Spec {
        name: "prop_group",
        args: &["name", "open"],
        more: false,
        body: true,
        handler: false,
    },
];

/// The HTML elements a plain element can be.
const TAGS: &[&str] = &[
    "a",
    "article",
    "aside",
    "b",
    "blockquote",
    "br",
    "button",
    "canvas",
    "code",
    "dd",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "i",
    "img",
    "input",
    "label",
    "li",
    "main",
    "mark",
    "nav",
    "ol",
    "option",
    "p",
    "pre",
    "progress",
    "s",
    "section",
    "select",
    "small",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "tr",
    "u",
    "ul",
    "details",
];

/// Elements that hold nothing.
const VOID: &[&str] = &["br", "hr", "img", "input"];

impl Parse for Input {
    fn parse(input: ParseStream<'_>) -> syn::Result<Input> {
        // `$crate` arrives as one ident-like token: take everything up to the `;`.
        let mut krate = TokenStream::new();
        while !input.peek(Token![;]) {
            krate.extend([input.parse::<TokenTree>()?]);
        }
        input.parse::<Token![;]>()?;
        let ui = input.parse()?;
        input.parse::<Token![,]>()?;
        let doc = input.parse()?;
        input.parse::<Token![,]>()?;
        let parent = input.parse()?;
        input.parse::<Token![;]>()?;
        let mut vars = BTreeSet::new();
        if input.peek(syn::token::Bracket) {
            let inner;
            bracketed!(inner in input);
            for v in Punctuated::<Ident, Token![,]>::parse_terminated(&inner)? {
                vars.insert(v.to_string());
            }
        }
        let items = parse_items(input)?;
        Ok(Input {
            krate,
            ui,
            doc,
            parent,
            vars,
            items,
        })
    }
}

fn parse_items(input: ParseStream<'_>) -> syn::Result<Vec<Named>> {
    let mut items = Vec::new();
    while !input.is_empty() {
        if input.peek(Token![,]) || input.peek(Token![;]) {
            input.parse::<TokenTree>()?;
            continue;
        }
        items.push(input.parse()?);
    }
    Ok(items)
}

fn parse_body(input: ParseStream<'_>) -> syn::Result<Vec<Named>> {
    let inner;
    braced!(inner in input);
    parse_items(&inner)
}

impl Parse for Named {
    fn parse(input: ParseStream<'_>) -> syn::Result<Named> {
        let name = if input.peek(Ident) && input.peek2(Token![@]) {
            let name = input.parse()?;
            input.parse::<Token![@]>()?;
            Some(name)
        } else {
            None
        };
        Ok(Named {
            name,
            item: input.parse()?,
        })
    }
}

impl Parse for Item {
    fn parse(input: ParseStream<'_>) -> syn::Result<Item> {
        if input.peek(LitStr) {
            return Ok(Item::Text(input.parse()?));
        }
        if input.peek(Token![if]) {
            input.parse::<Token![if]>()?;
            let cond = Expr::parse_without_eager_brace(input)?;
            let body = parse_body(input)?;
            return Ok(Item::If { cond, body });
        }
        if input.peek(Token![for]) {
            input.parse::<Token![for]>()?;
            let item = input.parse()?;
            input.parse::<Token![in]>()?;
            let items = Expr::parse_without_eager_brace(input)?;
            let by: Ident = input.parse()?;
            if by != "by" {
                return Err(syn::Error::new(
                    by.span(),
                    "a list is keyed: `for item in items by key { .. }`, the key computed from `item` (a `&T`)",
                ));
            }
            let key = Expr::parse_without_eager_brace(input)?;
            let body = parse_body(input)?;
            return Ok(Item::For { item, items, key, body });
        }
        let name: Ident = input.parse()?;
        let n = name.to_string();
        // A widget takes no classes, so `button.x` is the plain element where `button(..)` is the widget.
        let element = input.peek(Token![.]) && TAGS.contains(&n.as_str());
        if let Some(spec) = WIDGETS.iter().find(|w| w.name == n).filter(|_| !element) {
            // A widget is always a call, `separator()`, so it reads apart from a plain element (`div { .. }`).
            if !input.peek(syn::token::Paren) {
                let call = if spec.body {
                    format!("{n}() {{ .. }}")
                } else {
                    format!("{n}()")
                };
                return Err(syn::Error::new(
                    name.span(),
                    format!("`{n}` is a widget, written as a call: `{call}`"),
                ));
            }
            let inner;
            parenthesized!(inner in input);
            let args: Vec<Expr> = Punctuated::<Expr, Token![,]>::parse_terminated(&inner)?
                .into_iter()
                .collect();
            let wanted = spec.args.len();
            if args.len() < wanted || (!spec.more && args.len() > wanted) {
                let takes = if wanted == 0 {
                    "no arguments".to_owned()
                } else {
                    format!("({})", spec.args.join(", "))
                };
                return Err(syn::Error::new(
                    name.span(),
                    format!("`{n}` takes {takes}, given {}", args.len()),
                ));
            }
            let body = if input.peek(syn::token::Brace) {
                if !spec.body {
                    return Err(syn::Error::new(name.span(), format!("`{n}` holds no children")));
                }
                Some(parse_body(input)?)
            } else if spec.body {
                return Err(syn::Error::new(
                    name.span(),
                    format!("`{n}` holds children: `{n}(..) {{ .. }}`"),
                ));
            } else {
                None
            };
            let handler = parse_handler(input)?;
            if handler.is_some() && !spec.handler {
                return Err(syn::Error::new(name.span(), format!("`{n}` takes no handler")));
            }
            return Ok(Item::Widget {
                name,
                args,
                body,
                handler,
            });
        }
        if TAGS.contains(&n.as_str()) {
            return parse_element(input, name);
        }
        let near = WIDGETS
            .iter()
            .map(|w| w.name)
            .chain(TAGS.iter().copied())
            .min_by_key(|w| distance(w, &n))
            .filter(|w| distance(w, &n) <= 2);
        let msg = match near {
            Some(w) => format!("no widget or element `{n}`: did you mean `{w}`?"),
            None => format!("no widget or element `{n}`"),
        };
        Err(syn::Error::new(name.span(), msg))
    }
}

fn parse_handler(input: ParseStream<'_>) -> syn::Result<Option<Expr>> {
    if input.peek(Token![=>]) {
        input.parse::<Token![=>]>()?;
        Ok(Some(input.parse()?))
    } else {
        Ok(None)
    }
}

/// A hyphenated name: `sp-button`, `aria-label`, `data-id`.
fn parse_name(input: ParseStream<'_>) -> syn::Result<(String, Span)> {
    let first = Ident::parse_any(input)?;
    let span = first.span();
    let mut name = first.to_string();
    while input.peek(Token![-]) {
        input.parse::<Token![-]>()?;
        name.push('-');
        name.push_str(&Ident::parse_any(input)?.to_string());
    }
    Ok((name, span))
}

fn parse_element(input: ParseStream<'_>, tag: Ident) -> syn::Result<Item> {
    let mut classes = Vec::new();
    while input.peek(Token![.]) {
        input.parse::<Token![.]>()?;
        classes.push(parse_name(input)?.0);
    }
    let mut attrs = Vec::new();
    if input.peek(syn::token::Paren) {
        let inner;
        parenthesized!(inner in input);
        while !inner.is_empty() {
            let (name, span) = parse_name(&inner)?;
            if name.starts_with("on") && name.len() > 2 {
                return Err(syn::Error::new(
                    span,
                    format!("`{name}` isn't run: handle activation with `=> handler` after the element"),
                ));
            }
            let value = if name == "class" && inner.peek(Token![:]) {
                inner.parse::<Token![:]>()?;
                let (class, span) = parse_name(&inner)?;
                inner.parse::<Token![=]>()?;
                let on = inner.parse()?;
                attrs.push(Attr {
                    name: class,
                    span,
                    value: AttrValue::Class(on),
                });
                if !inner.is_empty() {
                    inner.parse::<Token![,]>()?;
                }
                continue;
            } else {
                inner.parse::<Token![=]>()?;
                if inner.peek(LitStr) {
                    AttrValue::Static(inner.parse()?)
                } else {
                    AttrValue::Bound(inner.parse()?)
                }
            };
            if attrs
                .iter()
                .any(|a: &Attr| a.name == name && !matches!(a.value, AttrValue::Class(_)))
            {
                return Err(syn::Error::new(span, format!("`{name}` is given twice")));
            }
            if name == "class" && matches!(value, AttrValue::Bound(_)) {
                return Err(syn::Error::new(
                    span,
                    "a class that comes and goes is `class:name = on`",
                ));
            }
            attrs.push(Attr { name, span, value });
            if !inner.is_empty() {
                inner.parse::<Token![,]>()?;
            }
        }
    }
    let body = if input.peek(syn::token::Brace) {
        if VOID.contains(&tag.to_string().as_str()) {
            return Err(syn::Error::new(tag.span(), format!("`<{tag}>` holds nothing")));
        }
        Some(parse_body(input)?)
    } else {
        None
    };
    let handler = parse_handler(input)?;
    Ok(Item::Element {
        tag,
        classes,
        attrs,
        body,
        handler,
    })
}

/// How many letters to change, add or take away to make `a` into `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let next = (last + usize::from(ca != cb)).min(row[j] + 1).min(row[j + 1] + 1);
            last = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// Escapes `text` for an attribute's value in double quotes.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

/// What expanding needs: the crate, the names of the UI, the page and the parent, and the values to clone into
/// closures.
#[derive(Clone)]
struct Cx {
    krate: TokenStream,
    ui: Ident,
    doc: Ident,
    parent: Ident,
    vars: BTreeSet<String>,
}

impl Input {
    fn expand(self) -> TokenStream {
        let site = Span::mixed_site();
        let cx = Cx {
            krate: self.krate,
            ui: Ident::new("__sprig_ui", site),
            doc: Ident::new("__sprig_doc", site),
            parent: Ident::new("__sprig_parent", site),
            vars: self.vars,
        };
        let (k, ui, doc, parent) = (&cx.krate, &cx.ui, &cx.doc, &cx.parent);
        let (ui_e, doc_e, parent_e) = (&self.ui, &self.doc, &self.parent);
        let items = cx.items(&self.items);
        quote! {
            let #ui: &mut #k::Ui = #ui_e;
            let #doc: &mut #k::Document = #doc_e;
            let #parent: #k::NodeId = #parent_e;
            #items
        }
    }
}

impl Cx {
    fn items(&self, items: &[Named]) -> TokenStream {
        let mut out = TokenStream::new();
        for named in items {
            let made = self.item(&named.item);
            out.extend(match &named.name {
                Some(name) => quote! { let #name = #made; },
                None => quote! { #made; },
            });
        }
        out
    }

    /// `let a = a.clone();` for each value of the page's in `tokens`.
    fn clones(&self, tokens: TokenStream, skip: Option<&Ident>) -> TokenStream {
        // Each name as the page wrote it, so it means what the page's code means by it.
        let mut found = BTreeMap::new();
        scan(tokens, &self.vars, &mut found);
        if let Some(skip) = skip {
            found.remove(&skip.to_string());
        }
        let found = found.into_values();
        // A method call, so a `&Var` is cloned into a `Var`, not into another reference.
        quote! { #(let #found = #found.clone();)* }
    }

    /// A closure of `body`, given the values it reads: `move || body`.
    fn closure(&self, body: &Expr) -> TokenStream {
        let clones = self.clones(body.to_token_stream(), None);
        quote! { { #clones move || #body } }
    }

    /// A handler: a closure of the page's (`|doc| ..`, made `move`), or an expression run on activation.
    fn handler(&self, h: &Expr) -> TokenStream {
        let clones = self.clones(h.to_token_stream(), None);
        match h {
            Expr::Closure(c) => {
                let mut c = c.clone();
                c.capture = Some(Token![move](Span::call_site()));
                quote! { { #clones #c } }
            }
            _ => quote! { { #clones move |_| { #h; } } },
        }
    }

    fn item(&self, item: &Item) -> TokenStream {
        let (k, ui, doc, parent) = (&self.krate, &self.ui, &self.doc, &self.parent);
        match item {
            Item::Text(t) => quote! { #ui.static_text(#doc, #parent, #t) },
            Item::If { cond, body } => {
                let cond = self.closure(cond);
                let inner = self.items(body);
                let clones = self.clones(inner.clone(), None);
                quote! {
                    #ui.show_if(#doc, #parent, #cond, {
                        #clones
                        move |#ui: &mut #k::Ui, #doc: &mut #k::Document, #parent: #k::NodeId| { #inner }
                    })
                }
            }
            Item::For { item, items, key, body } => {
                let key_clones = self.clones(key.to_token_stream(), Some(item));
                // In the row, its item is a value its closures clone.
                let mut row = self.clone();
                row.vars.insert(item.to_string());
                let inner = row.items(body);
                let body_clones = self.clones(inner.clone(), Some(item));
                quote! {
                    #ui.each(#doc, #parent, &(#items), { #key_clones move |#item: &_| #key }, {
                        #body_clones
                        move |#ui: &mut #k::Ui, #doc: &mut #k::Document, #parent: #k::NodeId, #item| { #inner }
                    })
                }
            }
            Item::Widget {
                name,
                args,
                body,
                handler,
            } => self.widget(name, args, body.as_deref(), handler.as_ref()),
            Item::Element {
                tag,
                classes,
                attrs,
                body,
                handler,
            } => {
                let mut markup = format!("<{tag}");
                let statics: Vec<&str> = classes.iter().map(String::as_str).collect();
                if !statics.is_empty() {
                    markup.push_str(&format!(" class=\"{}\"", escape(&statics.join(" "))));
                }
                let mut bound = TokenStream::new();
                let node = Ident::new("__sprig_node", Span::mixed_site());
                for a in attrs {
                    match &a.value {
                        AttrValue::Static(v) => {
                            if a.name == "class" {
                                // Joined with the shorthand classes above, if any.
                                if statics.is_empty() {
                                    markup.push_str(&format!(" class=\"{}\"", escape(&v.value())));
                                } else {
                                    markup = markup.replacen(
                                        &format!(" class=\"{}\"", escape(&statics.join(" "))),
                                        &format!(" class=\"{} {}\"", escape(&statics.join(" ")), escape(&v.value())),
                                        1,
                                    );
                                }
                            } else {
                                markup.push_str(&format!(" {}=\"{}\"", a.name, escape(&v.value())));
                            }
                        }
                        AttrValue::Bound(e) => {
                            let name = LitStr::new(&a.name, a.span);
                            let clones = self.clones(e.to_token_stream(), None);
                            bound.extend(quote! {
                                #ui.bind_attr(#doc, #node, #name, { #clones move || ::core::option::Option::Some(#e) });
                            });
                        }
                        AttrValue::Class(e) => {
                            let name = LitStr::new(&a.name, a.span);
                            let on = self.closure(e);
                            bound.extend(quote! { #ui.bind_class(#doc, #node, #name, #on); });
                        }
                    }
                }
                markup.push_str(&format!("></{tag}>"));
                let markup = LitStr::new(&markup, tag.span());
                let children = body.as_deref().map(|b| {
                    let inner = self.items(b);
                    quote! { { let #parent = #node; #inner } }
                });
                let on = handler.as_ref().map(|h| {
                    let h = self.handler(h);
                    quote! { #ui.on_click(#node, #h); }
                });
                quote! {{
                    let #node = #ui.element(#doc, #parent, #markup);
                    #bound
                    #children
                    #on
                    #node
                }}
            }
        }
    }

    fn widget(&self, name: &Ident, args: &[Expr], body: Option<&[Named]>, handler: Option<&Expr>) -> TokenStream {
        let (ui, doc, parent) = (&self.ui, &self.doc, &self.parent);
        let text = |e: &Expr| quote! { ::core::convert::AsRef::<str>::as_ref(&(#e)) };
        let call = match name.to_string().as_str() {
            "text" => match &args[0] {
                Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(_), ..
                }) => {
                    let all = quote! { #(#args),* };
                    let clones = self.clones(all.clone(), None);
                    let buf = Ident::new("__sprig_buf", Span::mixed_site());
                    quote! {
                        #ui.text_with(#doc, #parent, {
                            #clones
                            move |#buf: &mut ::std::string::String| {
                                let _ = ::core::fmt::Write::write_fmt(#buf, ::core::format_args!(#all));
                            }
                        })
                    }
                }
                e if args.len() == 1 => {
                    let f = self.closure(e);
                    quote! { #ui.text(#doc, #parent, #f) }
                }
                e => {
                    return syn::Error::new_spanned(e, "with more arguments, text's first is a format string")
                        .to_compile_error();
                }
            },
            "label" => {
                let t = text(&args[0]);
                quote! { #ui.label(#doc, #parent, #t) }
            }
            "button" => {
                let t = text(&args[0]);
                let h = handler.map_or_else(|| quote! { |_| {} }, |h| self.handler(h));
                quote! { #ui.button(#doc, #parent, #t, #h) }
            }
            "checkbox" | "field" | "plot" | "collapse" | "tree" | "toggle" | "search" | "prop_group" | "color"
            | "color3" => {
                let (t, v) = (text(&args[0]), &args[1]);
                quote! { #ui.#name(#doc, #parent, #t, &(#v)) }
            }
            "radio" => {
                let (t, v, this) = (text(&args[0]), &args[1], &args[2]);
                quote! { #ui.radio(#doc, #parent, #t, &(#v), #this) }
            }
            "slider" => {
                let (t, v, range) = (text(&args[0]), &args[1], &args[2]);
                quote! { #ui.slider(#doc, #parent, #t, &(#v), #range) }
            }
            "progress" => {
                let f = self.closure(&args[0]);
                quote! { #ui.progress(#doc, #parent, #f) }
            }
            "html" => {
                let t = text(&args[0]);
                quote! { #ui.html(#doc, #parent, #t) }
            }
            "window" | "panel" | "menu" | "prop" => {
                let t = text(&args[0]);
                quote! { #ui.#name(#doc, #parent, #t) }
            }
            "drag" | "drag_int" | "vec2" | "vec3" | "vec4" => {
                let (t, v, spec) = (text(&args[0]), &args[1], &args[2]);
                quote! { #ui.#name(#doc, #parent, #t, &(#v), #spec) }
            }
            "combo" | "list_box" | "list_box_multi" => {
                let (t, v, items) = (text(&args[0]), &args[1], &args[2]);
                quote! { #ui.#name(#doc, #parent, #t, &(#v), &(#items)) }
            }
            "tabs" => {
                let (labels, v) = (&args[0], &args[1]);
                quote! { #ui.tabs(#doc, #parent, &(#labels), &(#v)) }
            }
            "tool" => {
                let (t, on) = (text(&args[0]), self.closure(&args[1]));
                let h = handler.map_or_else(|| quote! { |_| {} }, |h| self.handler(h));
                quote! { #ui.tool(#doc, #parent, #t, #on, #h) }
            }
            "menu_item" => {
                let (t, keys) = (text(&args[0]), text(&args[1]));
                let h = handler.map_or_else(|| quote! { |_| {} }, |h| self.handler(h));
                quote! { #ui.menu_item(#doc, #parent, #t, #keys, #h) }
            }
            "menu_check" => {
                let (t, keys, v) = (text(&args[0]), text(&args[1]), &args[2]);
                quote! { #ui.menu_check(#doc, #parent, #t, #keys, &(#v)) }
            }
            // separator, space, row, group, grid, app, toolbar, tool_separator, status_bar, menu_bar, props
            _ => quote! { #ui.#name(#doc, #parent) },
        };
        match body {
            Some(b) => {
                let inner = self.items(b);
                let node = Ident::new("__sprig_node", Span::mixed_site());
                quote! {{
                    let #node = #call;
                    { let #parent = #node; #inner }
                    #node
                }}
            }
            None => call,
        }
    }
}

/// Finds the names in `vars` used in `tokens` as values: not after a `.` (a field or a method) or a
/// `::` (a path's).
fn scan(tokens: TokenStream, vars: &BTreeSet<String>, found: &mut BTreeMap<String, Ident>) {
    let mut after_dot = false;
    let mut colons = 0;
    for t in tokens {
        match t {
            TokenTree::Ident(i) => {
                let n = i.to_string();
                if !after_dot && colons < 2 && vars.contains(&n) {
                    found.entry(n).or_insert(i);
                }
                after_dot = false;
                colons = 0;
            }
            TokenTree::Punct(p) => {
                after_dot = p.as_char() == '.';
                colons = if p.as_char() == ':' { colons + 1 } else { 0 };
            }
            TokenTree::Group(g) => {
                scan(g.stream(), vars, found);
                after_dot = false;
                colons = 0;
            }
            TokenTree::Literal(_) => {
                after_dot = false;
                colons = 0;
            }
        }
    }
}
