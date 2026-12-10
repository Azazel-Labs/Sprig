//! Binding in markup: see [`Model`].

mod expr;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::rc::Rc;

use sprig_document::{Document, NodeId, Template};

use crate::{Binding, Bindings, Var};
use expr::Expr;

/// A value an expression in markup works with.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Num(f64),
    Str(Rc<str>),
}

impl Value {
    /// Whether it counts as true: `true`, a number but zero, or text that isn't empty.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
        }
    }

    /// It as a number: `true` is 1, text is read as a number (`NaN` when it isn't one).
    pub fn num(&self) -> f64 {
        match self {
            Value::Bool(b) => f64::from(u8::from(*b)),
            Value::Num(n) => *n,
            Value::Str(s) => s.trim().parse().unwrap_or(f64::NAN),
        }
    }
}

impl fmt::Display for Value {
    /// Whole numbers without a point (`3`, not `3.0`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => write!(f, "{}", *n as i64),
            Value::Num(n) => write!(f, "{n}"),
            Value::Str(s) => f.write_str(s),
        }
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Value {
        Value::Num(n)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.into())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s.into())
    }
}

/// A type a [`Model`] can name: what markup sees of it, and, for a value a control can write, how it's made
/// from what the control holds.
pub trait ToValue: 'static {
    fn to_value(&self) -> Value;

    /// It made from a control's value (text, or whether it's checked). `None`, as by default: it binds one way.
    fn from_value(value: &Value) -> Option<Self>
    where
        Self: Sized,
    {
        _ = value;
        None
    }
}

impl ToValue for bool {
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }

    fn from_value(value: &Value) -> Option<bool> {
        Some(value.truthy())
    }
}

impl ToValue for String {
    fn to_value(&self) -> Value {
        Value::Str(self.as_str().into())
    }

    fn from_value(value: &Value) -> Option<String> {
        Some(value.to_string())
    }
}

impl ToValue for Rc<str> {
    fn to_value(&self) -> Value {
        Value::Str(self.clone())
    }

    fn from_value(value: &Value) -> Option<Rc<str>> {
        Some(match value {
            Value::Str(s) => s.clone(),
            v => v.to_string().into(),
        })
    }
}

impl ToValue for &'static str {
    fn to_value(&self) -> Value {
        Value::Str((*self).into())
    }
}

macro_rules! numbers {
    ($($t:ty),*) => {$(
        impl ToValue for $t {
            fn to_value(&self) -> Value {
                Value::Num(*self as f64)
            }

            /// A number, or text that's one; the value is left alone when it isn't one, or doesn't fit.
            fn from_value(value: &Value) -> Option<$t> {
                let n = value.num();
                (n.is_finite() && (<$t>::MIN as f64) <= n && n <= <$t>::MAX as f64).then_some(n as $t)
            }
        }

        impl Record for $t {
            fn value(&self) -> Value {
                self.to_value()
            }
        }
    )*};
}

numbers!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize, f32, f64);

/// A record of a list a [`Model`] names, or a value whose fields markup reads (`item.name`).
pub trait Record: 'static {
    /// Field `name`, if it has one.
    fn field(&self, name: &str) -> Option<Value> {
        _ = name;
        None
    }

    /// What the record itself shows (`{{item}}`): for a list of plain values, the value.
    fn value(&self) -> Value {
        Value::Str("".into())
    }
}

impl Record for String {
    fn value(&self) -> Value {
        self.to_value()
    }
}

impl Record for Rc<str> {
    fn value(&self) -> Value {
        self.to_value()
    }
}

impl Record for &'static str {
    fn value(&self) -> Value {
        self.to_value()
    }
}

impl Record for bool {
    fn value(&self) -> Value {
        self.to_value()
    }
}

/// Values named for markup to bind, and how its text is translated.
///
///
/// ```
/// use sprig_bind::{Bindings, Model};
/// use sprig_document::Document;
///
/// let mut doc = Document::from_html(
///     "hud.html",
///     r#"<p>{{name}}: {{score}} points</p>
///        <div class=bar data-class-low="health < 20"></div>
///        <p data-if="score >= 100" data-t="high-score">High score!</p>
///        <input data-value=name>"#,
/// );
/// let mut binds = Bindings::new();
/// let (name, score, health) = (binds.var("Ada".to_owned()), binds.var(0u32), binds.var(100u8));
/// let model = Model::new(&binds);
/// model.value("name", &name).value("score", &score).value("health", &health);
/// let root = doc.tree().root();
/// assert!(model.bind(&mut binds, &mut doc, root).errors.is_empty());
///
/// score.set(120);
/// binds.flush(&mut doc);
/// ```
///
/// What markup can say:
///
/// - `{{expr}}` in text: the text shows the expression.
/// - `data-if="expr"`: the element is `hidden` unless the expression is true.
/// - `data-class-NAME="expr"`: class `NAME` is on while the expression is true.
/// - `data-attr-NAME="expr"`: attribute `NAME` is the expression; `false` leaves it off, `true` sets it empty.
/// - `data-value="expr"`: a text field's, slider's, select's or text area's value. When the expression is just a
///   name, the binding goes both ways: what the user types or picks is written to the value, given the
///   document's events with [`Bindings::take_events`].
/// - `data-checked="expr"`: whether a checkbox or radio button is checked; both ways when it's just a name.
/// - `data-t="key"`: the element's text is `key`'s translation (see [`Model::translate`]).
/// - `data-for="item in items"` (or `"item, i in items"`): the element is a template, copied once for each record
///   of the list `items`; inside it, `item` is the record and `i` its index. The copies go where the element was.
///   A list inside another isn't bound yet, and controls inside a list bind one way.
///
/// Expressions read names and their fields (`score`, `item.name`), numbers, strings in quotes, `true` and
/// `false`; they have `!` and `-`, `*`, `/`, `%`, `+` (which joins text), `-`, comparisons, `&&`, `||`,
/// `a ? b : c` and parentheses, and the functions `t(key, ...)` (a translation, with `{0}`, `{1}` filled from the
/// rest), `fixed(x, digits)` and `round(x)`. A list's name alone is how many records it has.
///
/// Each binding is an ordinary [`Bindings`] binding: it runs when a value it read changes, and the document's
/// setters skip what's unchanged, so a frame where nothing changed costs nothing. A list's copies are made and
/// taken away at its end as it grows and shrinks; every copy's bindings run when the list changes.
///
/// Cheap to clone: clones share their names, so one can be registered to after another binds (names are looked up
/// when bindings run; [`Model::bind`] reports those it doesn't know yet).
#[derive(Clone)]
pub struct Model {
    shared: Rc<Shared>,
}

struct Shared {
    names: RefCell<HashMap<String, Source>>,
    translate: RefCell<Option<Rc<Translate>>>,
    /// Written when the locale changes, so that translations run again.
    locale: Var<u64>,
}

type Translate = dyn Fn(&str, &mut String);

/// Reads a record's field (`None`: the record itself).
type Field = dyn Fn(Option<&str>) -> Value;

#[derive(Clone)]
enum Source {
    Value {
        get: Rc<dyn Fn() -> Value>,
        set: Rc<dyn Fn(&Value)>,
    },
    Record(Rc<Field>),
    List(Rc<dyn List>),
}

/// A list's records, read for markup.
trait List {
    fn len(&self) -> usize;
    fn item(&self, i: usize, field: Option<&str>) -> Value;
}

impl<T: Record> List for Var<Vec<T>> {
    fn len(&self) -> usize {
        self.with(Vec::len)
    }

    fn item(&self, i: usize, field: Option<&str>) -> Value {
        self.with(|v| {
            v.get(i)
                .and_then(|r| match field {
                    Some(f) => r.field(f),
                    None => Some(r.value()),
                })
                .unwrap_or_else(|| Value::Str("".into()))
        })
    }
}

impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.shared.names.borrow();
        let mut names: Vec<&String> = names.keys().collect();
        names.sort();
        f.debug_struct("Model").field("names", &names).finish_non_exhaustive()
    }
}

/// Something in markup that couldn't be bound: where, and what's wrong. The rest of the page is still bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindError {
    pub node: NodeId,
    pub message: String,
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for BindError {}

/// What [`Model::bind`] made: its bindings, to stop with [`Bindings::remove`], and what it couldn't bind.
#[derive(Debug, Default)]
pub struct Bound {
    pub bindings: Vec<Binding>,
    pub errors: Vec<BindError>,
}

impl Model {
    /// A model with no names, for values of `binds`.
    pub fn new(binds: &Bindings) -> Model {
        Model {
            shared: Rc::new(Shared {
                names: RefCell::default(),
                translate: RefCell::default(),
                locale: binds.var(0),
            }),
        }
    }

    fn name(&self, name: &str, source: Source) -> &Model {
        self.shared.names.borrow_mut().insert(name.to_owned(), source);
        self
    }

    /// Names `var` `name`. A control bound to it with just its name (`data-value=name`) writes it when the type
    /// can be made from what the control holds (see [`ToValue::from_value`]).
    pub fn value<T: ToValue>(&self, name: &str, var: &Var<T>) -> &Model {
        let (read, write) = (var.clone(), var.clone());
        self.name(
            name,
            Source::Value {
                get: Rc::new(move || read.with(T::to_value)),
                set: Rc::new(move |v| {
                    if let Some(t) = T::from_value(v) {
                        write.update(|old| *old = t);
                    }
                }),
            },
        )
    }

    /// Names `var` `name`, for markup to read its fields (`name.field`).
    pub fn record<T: Record>(&self, name: &str, var: &Var<T>) -> &Model {
        let var = var.clone();
        self.name(
            name,
            Source::Record(Rc::new(move |field| {
                var.with(|r| match field {
                    Some(f) => r.field(f),
                    None => Some(r.value()),
                })
                .unwrap_or_else(|| Value::Str("".into()))
            })),
        )
    }

    /// Names the list `var` `name`, for `data-for`.
    pub fn list<T: Record>(&self, name: &str, var: &Var<Vec<T>>) -> &Model {
        self.name(name, Source::List(Rc::new(var.clone())))
    }

    /// Translates text with `translate`, which writes key's text into the string it's given (empty). When it
    /// writes nothing, the key itself is shown. Markup's translations run again now, and whenever
    /// [`Model::locale_changed`] says the translations changed.
    pub fn translate(&self, translate: impl Fn(&str, &mut String) + 'static) -> &Model {
        *self.shared.translate.borrow_mut() = Some(Rc::new(translate));
        self.locale_changed();
        self
    }

    /// Runs markup's translations again at the next flush: call it when the language changes.
    pub fn locale_changed(&self) {
        self.shared.locale.update(|n| *n += 1);
    }

    /// Binds `root` and what's in it to the model's values, as their markup says.
    pub fn bind(&self, binds: &mut Bindings, doc: &mut Document, root: NodeId) -> Bound {
        let mut found = Found::default();
        let mut path = Vec::new();
        self.walk(doc, root, &mut path, None, &mut found);
        let mut bound = Bound {
            bindings: Vec::new(),
            errors: found.errors,
        };

        // Each list's place: before the node after its element, or the copies of the list that was there.
        let elements: Vec<NodeId> = found.lists.iter().map(|l| l.node).collect();
        let places: Vec<(NodeId, Option<NodeId>)> = elements
            .iter()
            .map(|&n| {
                let node = doc.tree().node(n);
                (node.parent().unwrap_or(n), node.next_sibling())
            })
            .collect();
        let mut lists: Vec<Rc<RefCell<ListCopies>>> = Vec::new();
        for (l, (parent, _)) in found.lists.into_iter().zip(&places) {
            doc.set_attr(l.node, "data-for", None);
            let template = match doc.take_template(l.node) {
                Ok(t) => t,
                Err(e) => {
                    bound.errors.push(BindError {
                        node: l.node,
                        message: format!("`data-for` can't be on this element: {e}"),
                    });
                    continue;
                }
            };
            lists.push(Rc::new(RefCell::new(ListCopies {
                parent: *parent,
                anchor: Anchor::Node(None),
                template,
                steps: l.steps,
                copies: Vec::new(),
                scope: l.scope,
                node: l.node,
            })));
        }
        for (i, list) in lists.iter().enumerate() {
            let next = places[elements.iter().position(|&e| e == list.borrow().node).unwrap_or(i)].1;
            let anchor = match next.and_then(|n| lists.iter().find(|l| l.borrow().node == n)) {
                Some(l) => Anchor::List(l.clone()),
                None => Anchor::Node(next),
            };
            list.borrow_mut().anchor = anchor;
        }

        // Lists first: a select's value is set once its options are there.
        for list in lists {
            let shared = self.shared.clone();
            let b = binds.add(
                doc,
                Box::new(move |doc, buf| list.borrow_mut().update(doc, buf, &shared)),
            );
            bound.bindings.push(b);
        }
        for (node, _, op) in found.steps {
            let Some(node) = resolve(doc, node, &op) else { continue };
            let writer = self.writer(&op);
            let shared = self.shared.clone();
            let b = binds.add(
                doc,
                Box::new(move |doc, buf| {
                    let env = Env {
                        shared: &shared,
                        item: None,
                    };
                    apply(&op, node, doc, buf, &env);
                }),
            );
            if let Some((any, set)) = writer {
                binds.add_writer(node, b, any, set);
            }
            bound.bindings.push(b);
        }
        bound
    }

    /// What writes a two-way binding's control back to its value, if it's one: whether it runs for every edit, and
    /// the writer.
    fn writer(&self, op: &Op) -> Option<(bool, impl FnMut(&Document, NodeId) + 'static)> {
        let (Op::Value(Expr::Name(name, None)) | Op::Checked(Expr::Name(name, None))) = op else {
            return None;
        };
        let checked = matches!(op, Op::Checked(_));
        let shared = self.shared.clone();
        let name = name.clone();
        Some((checked, move |doc: &Document, node| {
            let v = if checked {
                doc.checked(node).map(Value::Bool)
            } else {
                doc.value(node).map(Value::from)
            };
            // Edits are taken outside any binding's run, so reading the value here makes no dependency.
            let source = shared.names.borrow().get(&name).cloned();
            if let (Some(v), Some(Source::Value { set, get })) = (v, source)
                && get().to_string() != v.to_string()
            {
                set(&v);
            }
        }))
    }

    /// Finds what's bound in `node` and below: `path` is where `node` is in the list template being read, if any.
    fn walk(&self, doc: &Document, node: NodeId, path: &mut Vec<u32>, scope: Option<&Scope>, found: &mut Found) {
        let tree = doc.tree();
        let Some(n) = tree.get(node) else { return };
        if let Some(text) = n.text() {
            if text.contains("{{") {
                match self.segments(text, scope) {
                    Ok(segs) => found.push(scope, node, path, Op::Text(segs)),
                    Err(message) => found.errors.push(BindError { node, message }),
                }
            }
            return;
        }
        let Some(e) = n.element() else {
            // The document itself.
            self.element(doc, node, path, scope, found);
            return;
        };
        let atoms = doc.atoms();
        let tag = atoms.name(e.tag);
        if let Some(a) = e.attrs.iter().find(|a| atoms.name(a.name) == "data-for") {
            match (scope, self.scope_of(a.value.as_str())) {
                (Some(_), _) => found.errors.push(BindError {
                    node,
                    message: "a `data-for` inside another isn't bound: the inner list stays as written".into(),
                }),
                (None, Err(message)) => found.errors.push(BindError { node, message }),
                (None, Ok(s)) => {
                    let mut inner = Found::default();
                    self.element(doc, node, &mut Vec::new(), Some(&s), &mut inner);
                    found.errors.append(&mut inner.errors);
                    found.lists.push(ListFound {
                        node,
                        scope: s,
                        steps: inner.steps.into_iter().map(|(_, p, op)| (p, op)).collect(),
                    });
                    return;
                }
            }
        }
        // A control's own parts, and a text area's text, are its value's to show.
        if tag.starts_with("sprig-") || tag == "textarea" {
            self.attrs(doc, node, path, scope, found);
            return;
        }
        self.element(doc, node, path, scope, found);
    }

    /// An element's own bindings and its children's.
    fn element(&self, doc: &Document, node: NodeId, path: &mut Vec<u32>, scope: Option<&Scope>, found: &mut Found) {
        self.attrs(doc, node, path, scope, found);
        for (i, c) in doc.tree().children(node).enumerate() {
            path.push(i as u32);
            self.walk(doc, c, path, scope, found);
            path.pop();
        }
    }

    fn attrs(&self, doc: &Document, node: NodeId, path: &[u32], scope: Option<&Scope>, found: &mut Found) {
        let atoms = doc.atoms();
        let Some(e) = doc.tree().element(node) else { return };
        for a in e.attrs.iter() {
            let name = atoms.name(a.name);
            let Some(what) = name.strip_prefix("data-") else {
                continue;
            };
            let src = a.value.as_str();
            let op = match what {
                "t" => Ok(Op::T(src.into())),
                "if" => self.expr(src, scope).map(Op::Show),
                "value" => self.expr(src, scope).map(Op::Value),
                "checked" => self.expr(src, scope).map(Op::Checked),
                _ => {
                    if let Some(class) = what.strip_prefix("class-") {
                        self.expr(src, scope).map(|e| Op::Class(class.into(), e))
                    } else if let Some(attr) = what.strip_prefix("attr-") {
                        self.expr(src, scope).map(|e| Op::Attr(attr.into(), e))
                    } else {
                        continue;
                    }
                }
            };
            match op {
                Ok(op) => found.push(scope, node, path, op),
                Err(m) => found.errors.push(BindError {
                    node,
                    message: format!("`{name}=\"{src}\"`: {m}"),
                }),
            }
        }
    }

    /// The parts of text with `{{expr}}` in it.
    fn segments(&self, text: &str, scope: Option<&Scope>) -> Result<Vec<Seg>, String> {
        let mut segs = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find("{{") {
            if open > 0 {
                segs.push(Seg::Lit(rest[..open].into()));
            }
            let after = &rest[open + 2..];
            let Some(close) = after.find("}}") else {
                return Err(format!("`{{{{` with no `}}}}` in \"{}\"", text.trim()));
            };
            let e = self
                .expr(&after[..close], scope)
                .map_err(|m| format!("`{{{{{}}}}}`: {m}", &after[..close]))?;
            segs.push(Seg::Expr(e));
            rest = &after[close + 2..];
        }
        if !rest.is_empty() {
            segs.push(Seg::Lit(rest.into()));
        }
        Ok(segs)
    }

    /// Parses an expression and checks the names it reads.
    fn expr(&self, src: &str, scope: Option<&Scope>) -> Result<Expr, String> {
        let e = expr::parse(src).map_err(|e| e.to_string())?;
        let mut names = Vec::new();
        expr::names(&e, &mut names);
        let known = self.shared.names.borrow();
        for (name, field) in names {
            if let Some(s) = scope {
                if *name == *s.item {
                    continue;
                }
                if s.index.as_deref() == Some(name) {
                    if field.is_some() {
                        return Err(format!("`{name}` is an index, with no fields"));
                    }
                    continue;
                }
            }
            match known.get(name) {
                None => return Err(format!("the model has no value named `{name}`")),
                Some(Source::Value { .. }) if field.is_some() => {
                    return Err(format!(
                        "`{name}` is a value, with no fields: name it with `Model::record`"
                    ));
                }
                Some(Source::List(_)) if field.is_some() => {
                    return Err(format!("`{name}` is a list: its records are read with `data-for`"));
                }
                _ => {}
            }
        }
        Ok(e)
    }

    /// Reads `data-for`'s `item in items` or `item, i in items`.
    fn scope_of(&self, src: &str) -> Result<Scope, String> {
        let bad = || format!("`data-for=\"{src}\"`: write `item in items` or `item, index in items`");
        let (names, list) = src.split_once(" in ").ok_or_else(bad)?;
        let (item, index) = match names.split_once(',') {
            Some((i, x)) => (i.trim(), Some(x.trim())),
            None => (names.trim(), None),
        };
        let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !word(item) || !index.is_none_or(word) || !word(list.trim()) {
            return Err(bad());
        }
        match self.shared.names.borrow().get(list.trim()) {
            Some(Source::List(l)) => Ok(Scope {
                item: item.into(),
                index: index.map(Into::into),
                list: l.clone(),
            }),
            Some(_) => Err(format!("`{}` isn't a list: name it with `Model::list`", list.trim())),
            None => Err(format!("the model has no list named `{}`", list.trim())),
        }
    }
}

/// What a binding in markup does to its node.
enum Op {
    Text(Vec<Seg>),
    Show(Expr),
    Class(Rc<str>, Expr),
    Attr(Rc<str>, Expr),
    Value(Expr),
    Checked(Expr),
    T(Rc<str>),
}

enum Seg {
    Lit(Rc<str>),
    Expr(Expr),
}

/// A list's names inside its template: the record, its index, and the list.
struct Scope {
    item: Rc<str>,
    index: Option<Rc<str>>,
    list: Rc<dyn List>,
}

/// What [`Model::walk`] found: bindings (each a node, where it is in its template, and what it does), lists and
/// errors.
#[derive(Default)]
struct Found {
    steps: Vec<(NodeId, Vec<u32>, Op)>,
    lists: Vec<ListFound>,
    errors: Vec<BindError>,
}

impl Found {
    fn push(&mut self, scope: Option<&Scope>, node: NodeId, path: &[u32], op: Op) {
        let path = if scope.is_some() { path.to_vec() } else { Vec::new() };
        self.steps.push((node, path, op));
    }
}

struct ListFound {
    node: NodeId,
    scope: Scope,
    steps: Vec<(Vec<u32>, Op)>,
}

/// A list's copies in the page.
struct ListCopies {
    parent: NodeId,
    /// Where copies go when there are none.
    anchor: Anchor,
    template: Template,
    /// Its bindings: where each node is in a copy, and what it does.
    steps: Vec<(Vec<u32>, Op)>,
    copies: Vec<Copied>,
    scope: Scope,
    /// The element it was made from (now stale): for finding lists next to each other.
    node: NodeId,
}

struct Copied {
    root: NodeId,
    /// The node of each step, if the copy has it.
    nodes: Vec<Option<NodeId>>,
}

enum Anchor {
    Node(Option<NodeId>),
    /// Another list, which was next to this one: before its copies.
    List(Rc<RefCell<ListCopies>>),
}

impl Anchor {
    fn first(&self, doc: &Document, parent: NodeId) -> Option<NodeId> {
        match self {
            Anchor::Node(n) => n.filter(|&n| doc.tree().get(n).is_some_and(|n| n.parent() == Some(parent))),
            Anchor::List(l) => {
                let l = l.borrow();
                match l.copies.first() {
                    Some(c) => Some(c.root),
                    None => l.anchor.first(doc, parent),
                }
            }
        }
    }
}

impl ListCopies {
    fn update(&mut self, doc: &mut Document, buf: &mut String, shared: &Rc<Shared>) {
        let len = self.scope.list.len();
        while self.copies.len() > len {
            let c = self.copies.pop().expect("more copies than records");
            _ = doc.remove(c.root);
        }
        while self.copies.len() < len {
            let before = match self.copies.last() {
                Some(c) => doc.tree().node(c.root).next_sibling(),
                None => self.anchor.first(doc, self.parent),
            };
            let Ok(root) = doc.insert_template(self.parent, before, &self.template) else {
                break;
            };
            let nodes = self
                .steps
                .iter()
                .map(|(path, op)| {
                    let mut n = root;
                    for &i in path {
                        n = doc.tree().children(n).nth(i as usize)?;
                    }
                    resolve(doc, n, op)
                })
                .collect();
            self.copies.push(Copied { root, nodes });
        }
        for (i, c) in self.copies.iter().enumerate() {
            let env = Env {
                shared,
                item: Some((&self.scope, i)),
            };
            for ((_, op), node) in self.steps.iter().zip(&c.nodes) {
                if let Some(node) = *node {
                    apply(op, node, doc, buf, &env);
                }
            }
        }
    }
}

/// The node a binding writes: for a translation, the element's text.
fn resolve(doc: &mut Document, node: NodeId, op: &Op) -> Option<NodeId> {
    match op {
        Op::T(_) => crate::text_node(doc, node),
        _ => doc.tree().get(node).map(|_| node),
    }
}

/// What expressions read: the model, and a list's record.
struct Env<'a> {
    shared: &'a Rc<Shared>,
    item: Option<(&'a Scope, usize)>,
}

impl Env<'_> {
    fn eval(&self, e: &Expr) -> Value {
        expr::eval(e, &|n, f| self.name(n, f), &|k, args| self.translate(k, args))
    }

    fn name(&self, name: &str, field: Option<&str>) -> Value {
        if let Some((s, i)) = self.item {
            if *s.item == *name {
                return s.list.item(i, field);
            }
            if s.index.as_deref() == Some(name) {
                return Value::Num(i as f64);
            }
        }
        let source = self.shared.names.borrow().get(name).cloned();
        match source {
            Some(Source::Value { get, .. }) => get(),
            Some(Source::Record(r)) => r(field),
            Some(Source::List(l)) => Value::Num(l.len() as f64),
            None => Value::Str("".into()),
        }
    }

    fn translate(&self, key: &str, args: &[Value]) -> String {
        self.shared.locale.with(|_| ());
        let mut text = String::new();
        let translate = self.shared.translate.borrow().clone();
        if let Some(t) = translate {
            t(key, &mut text);
        }
        if text.is_empty() {
            text.push_str(key);
        }
        if args.is_empty() || !text.contains('{') {
            return text;
        }
        let mut out = String::with_capacity(text.len());
        expr::fill(&text, args, &mut out);
        out
    }
}

fn apply(op: &Op, node: NodeId, doc: &mut Document, buf: &mut String, env: &Env<'_>) {
    match op {
        Op::Text(segs) => {
            buf.clear();
            for s in segs {
                match s {
                    Seg::Lit(t) => buf.push_str(t),
                    Seg::Expr(e) => _ = write!(buf, "{}", env.eval(e)),
                }
            }
            doc.set_text(node, buf);
        }
        Op::Show(e) => {
            let show = env.eval(e).truthy();
            doc.set_attr(node, "hidden", (!show).then_some(""));
        }
        Op::Class(class, e) => {
            let on = env.eval(e).truthy();
            doc.set_class(node, class, on);
        }
        Op::Attr(name, e) => match env.eval(e) {
            Value::Bool(false) => _ = doc.set_attr(node, name, None),
            Value::Bool(true) => _ = doc.set_attr(node, name, Some("")),
            v => {
                buf.clear();
                _ = write!(buf, "{v}");
                doc.set_attr(node, name, Some(buf));
            }
        },
        Op::Value(e) => {
            buf.clear();
            _ = write!(buf, "{}", env.eval(e));
            if doc.value(node) != Some(buf.as_str()) {
                doc.set_value(node, buf);
            }
        }
        Op::Checked(e) => {
            let on = env.eval(e).truthy();
            doc.set_checked(node, on);
        }
        Op::T(key) => {
            let text = env.translate(key, &[]);
            doc.set_text(node, &text);
        }
    }
}

#[cfg(test)]
mod tests;
