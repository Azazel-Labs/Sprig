//! What keyboard a text field wants, worked out as browsers do: its `inputmode`, else its `type`; the label of
//! the key that ends typing (`enterkeyhint`); when letters start capitalized (`autocapitalize`, from the field or
//! its form); and whether the keyboard may correct words (`autocorrect`, else `spellcheck`). Sprig's on-screen
//! keyboard lays itself out by these, and hosts pass them to a system keyboard.

use sprig_dom::diag::suggest;
use sprig_dom::{Atom, Atoms, Diagnostic, NodeId, SourceId, Span, Tree};

use crate::Document;
use crate::focus::User;

/// The keys a text field wants: its `inputmode`, else what its `type` implies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InputMode {
    /// `inputmode=none`: the page shows keys of its own, so no on-screen keyboard opens. A real keyboard still
    /// types.
    None,
    /// Letters: `inputmode=text`, or a field with no other.
    #[default]
    Text,
    /// Digits and the decimal point: `inputmode=decimal`.
    Decimal,
    /// Digits alone: `inputmode=numeric`, for a PIN or a code.
    Numeric,
    /// A phone pad, with `+`, `*` and `#`: `inputmode=tel` or `type=tel`.
    Tel,
    /// Letters, with a search key: `inputmode=search` or `type=search`.
    Search,
    /// Letters with `@` and `.` at hand: `inputmode=email` or `type=email`.
    Email,
    /// Letters with `/`, `.` and `.com` at hand: `inputmode=url` or `type=url`.
    Url,
    /// `type=number` with no `inputmode`: digits with a sign and a decimal point.
    Number,
}

impl InputMode {
    /// Every mode, in the order of the C API's numbers.
    pub const ALL: [InputMode; 9] = [
        InputMode::None,
        InputMode::Text,
        InputMode::Decimal,
        InputMode::Numeric,
        InputMode::Tel,
        InputMode::Search,
        InputMode::Email,
        InputMode::Url,
        InputMode::Number,
    ];

    /// Its `inputmode` keyword; `number` for [`InputMode::Number`], which is `type=number`'s.
    pub fn name(self) -> &'static str {
        match self {
            InputMode::None => "none",
            InputMode::Text => "text",
            InputMode::Decimal => "decimal",
            InputMode::Numeric => "numeric",
            InputMode::Tel => "tel",
            InputMode::Search => "search",
            InputMode::Email => "email",
            InputMode::Url => "url",
            InputMode::Number => "number",
        }
    }

    /// The mode an `inputmode` value names, ignoring case and spaces around it; `None` for one it doesn't.
    pub fn parse(value: &str) -> Option<InputMode> {
        let v = value.trim();
        InputMode::ALL
            .into_iter()
            .filter(|&m| m != InputMode::Number)
            .find(|m| v.eq_ignore_ascii_case(m.name()))
    }

    /// Whether its keyboard is a pad of digits, not letters.
    pub fn is_pad(self) -> bool {
        matches!(
            self,
            InputMode::Decimal | InputMode::Numeric | InputMode::Tel | InputMode::Number
        )
    }
}

/// What the key that ends typing says and does: the field's `enterkeyhint`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EnterKey {
    /// The page didn't say: Sprig's keyboard shows Done (Search in a search field), and a host shows its own.
    #[default]
    Default,
    /// A line break in a text area; in a one-line field, submits it.
    Enter,
    /// Closes the keyboard.
    Done,
    /// Submits the field, to go where it says.
    Go,
    /// Moves the focus on, as Tab does.
    Next,
    /// Moves the focus back, as Shift+Tab does.
    Previous,
    /// Submits the field, to search.
    Search,
    /// Submits the field, to send it.
    Send,
}

impl EnterKey {
    /// Every hint, in the order of the C API's numbers.
    pub const ALL: [EnterKey; 8] = [
        EnterKey::Default,
        EnterKey::Enter,
        EnterKey::Done,
        EnterKey::Go,
        EnterKey::Next,
        EnterKey::Previous,
        EnterKey::Search,
        EnterKey::Send,
    ];

    /// Its `enterkeyhint` keyword; `default` for [`EnterKey::Default`].
    pub fn name(self) -> &'static str {
        match self {
            EnterKey::Default => "default",
            EnterKey::Enter => "enter",
            EnterKey::Done => "done",
            EnterKey::Go => "go",
            EnterKey::Next => "next",
            EnterKey::Previous => "previous",
            EnterKey::Search => "search",
            EnterKey::Send => "send",
        }
    }

    /// The hint an `enterkeyhint` value names; `None` for one it doesn't.
    pub fn parse(value: &str) -> Option<EnterKey> {
        let v = value.trim();
        EnterKey::ALL[1..]
            .iter()
            .copied()
            .find(|k| v.eq_ignore_ascii_case(k.name()))
    }

    /// Whether it submits the field (in a one-line field, for [`EnterKey::Enter`]).
    pub fn submits(self) -> bool {
        matches!(self, EnterKey::Go | EnterKey::Search | EnterKey::Send | EnterKey::Enter)
    }
}

/// When letters start capitalized: the field's `autocapitalize`, else its form's (except for an email, url or
/// password input's, as in browsers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Capitalize {
    /// The page didn't say: Sprig's keyboard leaves Shift alone, and a host does what it does.
    #[default]
    Default,
    /// `none` or `off`: never.
    None,
    /// `sentences` or `on`: each sentence's first letter.
    Sentences,
    /// `words`: each word's first letter.
    Words,
    /// `characters`: every letter.
    Characters,
}

impl Capitalize {
    /// Every value, in the order of the C API's numbers.
    pub const ALL: [Capitalize; 5] = [
        Capitalize::Default,
        Capitalize::None,
        Capitalize::Sentences,
        Capitalize::Words,
        Capitalize::Characters,
    ];

    /// Its `autocapitalize` keyword; `default` for [`Capitalize::Default`].
    pub fn name(self) -> &'static str {
        match self {
            Capitalize::Default => "default",
            Capitalize::None => "none",
            Capitalize::Sentences => "sentences",
            Capitalize::Words => "words",
            Capitalize::Characters => "characters",
        }
    }

    /// The value an `autocapitalize` value names (`off` is `none`, `on` is `sentences`); `None` for one it
    /// doesn't.
    pub fn parse(value: &str) -> Option<Capitalize> {
        let v = value.trim();
        if v.eq_ignore_ascii_case("off") {
            return Some(Capitalize::None);
        }
        if v.eq_ignore_ascii_case("on") {
            return Some(Capitalize::Sentences);
        }
        Capitalize::ALL[1..]
            .iter()
            .copied()
            .find(|c| v.eq_ignore_ascii_case(c.name()))
    }
}

/// What keyboard a text field wants: see [`Document::input_hints`]. Sprig's on-screen keyboard lays itself out
/// by it, and a host passes it to a system keyboard: docs/guide.md maps each mode to iOS, Android, Xbox and
/// Steam keyboard types. The default is a plain `input`'s: text, corrected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextInputHints {
    pub mode: InputMode,
    pub enter: EnterKey,
    pub capitalize: Capitalize,
    /// Whether the keyboard may correct and suggest words: the field's (or its form's) `autocorrect`, else
    /// `spellcheck` on it or around it, else on for [`InputMode::Text`] and [`InputMode::Search`] fields that
    /// aren't secret.
    pub autocorrect: bool,
    /// A `textarea`: Enter can type line breaks. Read from the element, not set.
    pub multiline: bool,
    /// A password (`type=password`): a host keeps its input method off and its keyboard from learning words.
    pub secret: bool,
}

impl Default for TextInputHints {
    fn default() -> TextInputHints {
        TextInputHints {
            mode: InputMode::Text,
            enter: EnterKey::Default,
            capitalize: Capitalize::Default,
            autocorrect: true,
            multiline: false,
            secret: false,
        }
    }
}

impl TextInputHints {
    /// Whether a field of `mode` corrects words when nothing says.
    pub fn default_autocorrect(mode: InputMode, secret: bool) -> bool {
        !secret && matches!(mode, InputMode::Text | InputMode::Search)
    }
}

/// The attributes that give hints, and the keywords each takes.
const HINT_ATTRS: [(&str, &[&str]); 5] = [
    (
        "inputmode",
        &["none", "text", "decimal", "numeric", "tel", "search", "email", "url"],
    ),
    (
        "enterkeyhint",
        &["enter", "done", "go", "next", "previous", "search", "send"],
    ),
    (
        "autocapitalize",
        &["none", "off", "sentences", "on", "words", "characters"],
    ),
    ("autocorrect", &["on", "off", ""]),
    ("spellcheck", &["true", "false", ""]),
];

/// Whether `name` is an attribute that gives a text field's hints.
pub(crate) fn is_hint_attr(name: &str) -> bool {
    HINT_ATTRS.iter().any(|(n, _)| *n == name)
}

/// The warning for hint attribute `name` with value `value`, or `None` when Sprig knows it. Only text fields read
/// `inputmode` and `enterkeyhint`, and only they and forms read `autocapitalize` and `autocorrect`: elsewhere
/// they're warnings too (`tag` is the element's).
fn hint_problem(name: &str, value: &str, tag: &str, source: SourceId, span: Span) -> Option<Diagnostic> {
    let (_, known) = HINT_ATTRS.iter().find(|(n, _)| *n == name)?;
    let v = value.trim();
    let field = matches!(tag, "input" | "textarea");
    let read_here = match name {
        "inputmode" | "enterkeyhint" => field,
        "autocapitalize" | "autocorrect" => field || tag == "form",
        _ => true,
    };
    if !read_here {
        let d = Diagnostic::warning(
            "unused-input-hint",
            source,
            span,
            format!("`{name}` on a `<{tag}>` isn't read: Sprig reads it on text fields"),
        );
        let where_ = if matches!(name, "autocapitalize" | "autocorrect") {
            "an `input`, a `textarea` or their `form`"
        } else {
            "an `input` or a `textarea`"
        };
        return Some(d.with_help(format!("put it on {where_}")));
    }
    if known.iter().any(|k| v.eq_ignore_ascii_case(k)) {
        return None;
    }
    let fallback = match name {
        "inputmode" => "the field's keyboard follows its `type`",
        "enterkeyhint" => "the keyboard's Enter key keeps its usual label",
        "autocapitalize" => "letters capitalize as the keyboard usually does",
        _ => "the keyboard corrects words as it usually does",
    };
    let shown: Vec<&str> = known.iter().copied().filter(|k| !k.is_empty()).collect();
    let help = if name == "inputmode" && v.eq_ignore_ascii_case("number") {
        "`numeric` gives digits alone and `decimal` digits with a decimal point; `type=\"number\"` adds a sign"
            .to_string()
    } else {
        match suggest(v, shown.iter().copied()) {
            Some(s) => format!("did you mean `{s}`? `{name}` is one of {}", shown.join(", ")),
            None => format!("`{name}` is one of {}", shown.join(", ")),
        }
    };
    let d = Diagnostic::warning(
        "unknown-input-hint",
        source,
        span,
        format!("`{name}=\"{value}\"` isn't a value Sprig knows; {fallback}"),
    )
    .with_help(help);
    Some(d)
}

/// Pushes to `out` a warning for each hint attribute in `root`'s subtree that Sprig doesn't know or doesn't read
/// there, in `source`. Nothing to look for on a page that never names them.
pub(crate) fn hint_problems(tree: &Tree, atoms: &Atoms, root: NodeId, source: SourceId, out: &mut Vec<Diagnostic>) {
    let names: Vec<(&str, Atom)> = HINT_ATTRS
        .iter()
        .filter_map(|(n, _)| Some((*n, atoms.get(n)?)))
        .collect();
    if names.is_empty() {
        return;
    }
    for n in tree.descendants(root) {
        let Some(e) = tree.element(n) else { continue };
        for &(name, atom) in &names {
            if let Some(a) = e.attr(atom)
                && let Some(d) = hint_problem(name, a.value.as_str(), atoms.name(e.tag), source, a.value_span)
            {
                out.push(d);
            }
        }
    }
}

/// An on/off attribute's value: empty is on; anything else Sprig doesn't know is `None`.
fn on_off(v: &str, on: &str, off: &str) -> Option<bool> {
    let v = v.trim();
    if v.is_empty() || v.eq_ignore_ascii_case(on) {
        Some(true)
    } else if v.eq_ignore_ascii_case(off) {
        Some(false)
    } else {
        None
    }
}

impl Document {
    /// What keyboard the field `user` is editing wants, for a host's system keyboard or Sprig's own; `None`
    /// when they aren't editing one.
    pub fn input_hints(&self, user: User) -> Option<TextInputHints> {
        self.input_hints_of(self.editing(user)?)
    }

    /// What keyboard text field `node` wants, from its attributes and its form's; `None` when it isn't a text
    /// field.
    pub fn input_hints_of(&self, node: NodeId) -> Option<TextInputHints> {
        let f = &self.fields.list[self.field_index(node)?];
        let (multiline, secret) = (f.multiline, f.password);
        let typed = if multiline {
            InputMode::Text
        } else {
            match self.attr(node, "type").map(str::trim) {
                Some(t) if t.eq_ignore_ascii_case("search") => InputMode::Search,
                Some(t) if t.eq_ignore_ascii_case("email") => InputMode::Email,
                Some(t) if t.eq_ignore_ascii_case("url") => InputMode::Url,
                Some(t) if t.eq_ignore_ascii_case("tel") => InputMode::Tel,
                Some(t) if t.eq_ignore_ascii_case("number") => InputMode::Number,
                _ => InputMode::Text,
            }
        };
        let mode = self.attr(node, "inputmode").and_then(InputMode::parse).unwrap_or(typed);
        let enter = self
            .attr(node, "enterkeyhint")
            .and_then(EnterKey::parse)
            .unwrap_or_default();
        // A form's doesn't reach an address or a password, as in browsers.
        let address = secret || matches!(typed, InputMode::Email | InputMode::Url);
        let capitalize = if address {
            self.attr(node, "autocapitalize")
        } else {
            self.own_or_form(node, "autocapitalize")
        };
        let capitalize = capitalize.and_then(Capitalize::parse).unwrap_or_default();
        let autocorrect = self
            .attr(node, "autocorrect")
            .and_then(|v| on_off(v, "on", "off"))
            .unwrap_or_else(|| self.inherited_autocorrect(node, mode, secret));
        Some(TextInputHints {
            mode,
            enter,
            capitalize,
            autocorrect,
            multiline,
            secret,
        })
    }

    /// Gives text field `node` `hints`, as attributes, for building without markup: `inputmode` (`type=number`
    /// for [`InputMode::Number`]), `enterkeyhint`, `autocapitalize`, `autocorrect` when it differs from what
    /// the field would read without it, and `type=password` for a secret `input`. [`Capitalize::Default`] takes
    /// the attribute away, leaving it to the field's form. [`TextInputHints::multiline`] is the element's (a
    /// `textarea`) and isn't set. Returns whether anything changed; false too when `node` isn't a text field.
    pub fn set_input_hints(&mut self, node: NodeId, hints: TextInputHints) -> bool {
        let Some(i) = self.field_index(node) else {
            return false;
        };
        let area = self.fields.list[i].multiline;
        let mut changed = false;
        if !area {
            let is = |d: &Document, name: &str| {
                d.attr(node, "type")
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case(name))
            };
            if hints.secret {
                changed |= self.set_attr(node, "type", Some("password"));
            } else if hints.mode == InputMode::Number {
                changed |= self.set_attr(node, "type", Some("number"));
            } else if is(self, "password") || is(self, "number") {
                // Any other type keeps saying what the field is (an `email` field's value is checked as one).
                changed |= self.set_attr(node, "type", None);
            }
        }
        let mode = (hints.mode != InputMode::Number).then(|| hints.mode.name());
        changed |= self.set_attr(node, "inputmode", mode);
        let enter = (hints.enter != EnterKey::Default).then(|| hints.enter.name());
        changed |= self.set_attr(node, "enterkeyhint", enter);
        let capitalize = (hints.capitalize != Capitalize::Default).then(|| hints.capitalize.name());
        changed |= self.set_attr(node, "autocapitalize", capitalize);
        // Left out when the form, `spellcheck` or the mode already say the same.
        let usual = self
            .input_hints_of(node)
            .is_some_and(|h| self.inherited_autocorrect(node, h.mode, h.secret));
        let correct = (hints.autocorrect != usual).then_some(if hints.autocorrect { "on" } else { "off" });
        changed |= self.set_attr(node, "autocorrect", correct);
        changed
    }

    /// Element `node`'s attribute `name`, else its form's.
    fn own_or_form(&self, node: NodeId, name: &str) -> Option<&str> {
        self.attr(node, name).or_else(|| self.attr(self.form_of(node)?, name))
    }

    /// Whether text field `node` may be corrected when its own `autocorrect` doesn't say: its form's, else
    /// `spellcheck` on it or around it, else what `mode` usually does.
    fn inherited_autocorrect(&self, node: NodeId, mode: InputMode, secret: bool) -> bool {
        self.form_of(node)
            .and_then(|f| self.attr(f, "autocorrect"))
            .and_then(|v| on_off(v, "on", "off"))
            .or_else(|| {
                std::iter::once(node)
                    .chain(self.tree.ancestors(node))
                    .find_map(|n| self.attr(n, "spellcheck"))
                    .and_then(|v| on_off(v, "true", "false"))
            })
            .unwrap_or_else(|| TextInputHints::default_autocorrect(mode, secret))
    }

    /// Takes in hint attribute `name` set on `node` from code: a value Sprig doesn't know is a warning, as in
    /// markup, and open on-screen keyboards follow the field they're typing into.
    pub(crate) fn hint_attr_changed(&mut self, node: NodeId, name: &str) {
        if let Some(value) = self.attr(node, name).map(str::to_owned) {
            let (value, tag) = (value.as_str(), self.tag_name(node).unwrap_or("").to_owned());
            let tag = tag.as_str();
            // Checked against an empty span first, so a value warned of once isn't given another source.
            if let Some(d) = hint_problem(name, value, tag, self.page, Span::new(0, 0))
                && !self
                    .parse_diagnostics
                    .iter()
                    .any(|p| p.code == d.code && p.message == d.message)
            {
                let text = format!("<{tag} {name}=\"{value}\">");
                let start = tag.len() + name.len() + 4;
                let span = Span::new(start, start + value.len());
                let source = self.sources.add(format!("`{name}` set from code"), text);
                let d = hint_problem(name, value, tag, source, span).expect("the same problem");
                self.parse_diagnostics.push(d);
            }
        }
        self.refit_keyboards();
    }
}
