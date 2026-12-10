//! Text fields, edited by each user apart. An `<input>` holds an anonymous `sprig-text` box with one text node,
//! which shows its value (or its placeholder, or dots for a password), so typing goes through the plain-text
//! path of [`Document::set_text`]. Each user editing a field has a caret and a selection of their own: small
//! absolutely positioned `sprig-caret` and `sprig-selection` boxes in the text box, moved with translates once
//! the text is laid out, so moving a caret restyles and lays out nothing. The text box itself is translated to
//! keep the caret that moved last in view.
//!
//! A user can type on a keyboard the host has, or on Sprig's own on-screen keyboard: a `sprig-keyboard` of
//! `sprig-key`s per user, placed by the field being edited, which the page styles with CSS like any other
//! element. While a user's keyboard is open their focus moves through its keys alone, and nobody else's focus
//! can reach them, so several players can type at once without the system keyboard taking everyone's input.
//!
//! An input method's composition (see [`crate::Input::Compose`]) is shown in the field, underlined by a
//! `sprig-preedit` box, but isn't part of the value until it's committed.
//!
//! A `<textarea>` is a text field over several lines: see [`area`].

use std::ops::Range;

use sprig_dom::{Atom, Diagnostic, ElementState, NodeId, NodeKind, SourceId, Span, Tree, USERS};
use sprig_layout::{LayoutResult, Rect};

use crate::controls::{CONTROL_TYPES, Kind};
use crate::focus::{FocusFrom, Key, KeyOutcome, User};
use crate::{Damage, Document};

const USER_COUNT: usize = USERS as usize;

/// What a password field shows for each character.
const DOT: char = '\u{2022}';

/// The `type`s of an `input` that are text fields; the rest are planned.
const TEXT_TYPES: &[&str] = &["text", "search", "email", "url", "tel", "number", "password"];

/// How a user types into text fields: see [`Document::set_keyboard_mode`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardMode {
    /// On a keyboard the host has: a physical one, or the system's on-screen keyboard, which the host shows
    /// while [`Document::editing`] says the user is in a field. Text comes in through
    /// [`Document::insert_text`], and Enter in a field submits it ([`KeyOutcome::Submitted`]).
    #[default]
    Host,
    /// On Sprig's own on-screen keyboard, one per user: Enter (or a click) on a field opens it by the field,
    /// the user's focus moves through its keys alone until it closes, and its keys type into the field. The
    /// system keyboard, which takes every player's input away while it's up, isn't involved. The keyboard is
    /// a `sprig-keyboard` element (with `data-user`) of `sprig-keyrow`s of `sprig-key`s (with `data-key`),
    /// styled by the page's CSS.
    OnScreen,
}

/// Where a user's caret and selection are in the field they're editing: see [`Document::selection`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The `input` element.
    pub field: NodeId,
    /// Byte offsets in the field's value: where the selection started, and where the caret is (the same when
    /// nothing is selected).
    pub anchor: usize,
    pub caret: usize,
}

impl Selection {
    /// What's selected, as a byte range of the value; empty when nothing is.
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
}

/// One user's caret and selection boxes in a field.
#[derive(Clone, Copy, Debug)]
struct Marks {
    caret: NodeId,
    selection: NodeId,
    /// A text area's two more selection boxes, for a selection over several lines.
    more: Option<[NodeId; 2]>,
}

/// Where each editing user's caret and selection go in a field: the caret's x, and the selection's left and
/// right, in pixels from the text box's left.
type Places = [Option<(f32, f32, f32)>; USER_COUNT];

/// An `input` element and the anonymous content that shows its value.
#[derive(Debug)]
struct Field {
    node: NodeId,
    /// Its `sprig-text` box, and the text node in it.
    inner: NodeId,
    text: NodeId,
    value: String,
    password: bool,
    /// Made the first time each user edits it.
    marks: [Option<Marks>; USER_COUNT],
    /// How far its text box is translated left.
    scroll: f32,
    /// The user whose caret it keeps in view: the one who last moved theirs.
    follow: Option<User>,
    /// An input method's composition in it, if a user is composing.
    preedit: Preedit,
    /// Where each editing user's caret was placed last, in pixels from the text box's left edge, scrolled.
    carets: [f32; USER_COUNT],
    /// A `textarea`: its value has lines, and its marks are placed on them.
    multiline: bool,
    /// A text area's: each editing user's caret's line's top and height, in pixels from the text box's top.
    rows: [(f32, f32); USER_COUNT],
    /// Whether a user has edited it (a text area's value no longer follows its starting text).
    dirty: bool,
    /// Whether a caret moved since a text area was last scrolled to its followed one.
    reveal: bool,
}

impl Field {
    fn new(node: NodeId, inner: NodeId, text: NodeId, value: String, multiline: bool) -> Self {
        Field {
            node,
            inner,
            text,
            value,
            password: false,
            marks: [None; USER_COUNT],
            scroll: 0.0,
            follow: None,
            preedit: Preedit::default(),
            carets: [0.0; USER_COUNT],
            multiline,
            rows: [(0.0, 0.0); USER_COUNT],
            dirty: false,
            reveal: false,
        }
    }
}

/// An input method's composition in a field: text shown at a place in the value, not yet in it. One user
/// composes in a field at a time.
#[derive(Debug, Default)]
struct Preedit {
    /// Whose it is; `None` while nobody composes.
    user: Option<User>,
    /// The byte of the value it's shown at.
    at: usize,
    text: String,
    /// The part of `text` the input method has selected, in bytes (the caret, when empty).
    cursor: (usize, usize),
    /// The `sprig-preedit` box that underlines it, made the first time it's shown.
    mark: Option<NodeId>,
}

/// What an on-screen key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// Types its letter (capitalized with Shift), or its symbol on the symbols page.
    Char(char, char),
    Shift,
    Symbols,
    Backspace,
    Space,
    Done,
}

/// The letters page's rows of characters, and the symbols page's, key for key.
const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
const SYMBOLS: [&str; 4] = ["1234567890", "!@#$%^&*()", "-_=+;:'\"/", "<>\\|~`?"];

#[derive(Debug)]
struct OsKey {
    node: NodeId,
    /// Its text node, relabeled with Shift and the page.
    label: NodeId,
    action: Action,
}

/// One user's on-screen keyboard.
#[derive(Debug)]
struct Keyboard {
    root: NodeId,
    keys: Vec<OsKey>,
    open: bool,
    shift: bool,
    symbols: bool,
}

impl Keyboard {
    fn has(&self, node: NodeId) -> bool {
        self.keys.iter().any(|k| k.node == node)
    }

    fn label(&self, action: Action) -> String {
        match action {
            Action::Char(_, s) if self.symbols => s.to_string(),
            Action::Char(l, _) if self.shift => l.to_ascii_uppercase().to_string(),
            Action::Char(l, _) => l.to_string(),
            Action::Shift => "Shift".into(),
            Action::Symbols => (if self.symbols { "abc" } else { "?123" }).into(),
            Action::Backspace => "Back".into(),
            Action::Space => "space".into(),
            Action::Done => "Done".into(),
        }
    }
}

/// Every text field, and each user's editing and keyboard.
#[derive(Debug, Default)]
pub(crate) struct Fields {
    list: Vec<Field>,
    edits: [Option<Selection>; USER_COUNT],
    modes: [KeyboardMode; USER_COUNT],
    keyboards: [Option<Keyboard>; USER_COUNT],
    /// What a field shows, spelled out here to keep its memory.
    shown: String,
    /// How many of the fields are text areas, and whether one's starting text changed since the last update.
    areas: usize,
    areas_stale: bool,
}

impl Fields {
    /// Whether an update has carets or keyboards to place.
    pub(crate) fn placing(&self) -> bool {
        self.edits.iter().any(Option::is_some)
    }
}

/// The char boundary before `at` in `s` (0 at the start), and after it (the end at the end).
fn prev(s: &str, at: usize) -> usize {
    s[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn next(s: &str, at: usize) -> usize {
    s[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

/// Whether `c` is part of a word, for moving and deleting by words.
fn wordy(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The start of the word before byte `at` of `s`: back over what isn't a word, then over the word.
pub(crate) fn word_start(s: &str, at: usize) -> usize {
    let mut chars = s[..at].char_indices().rev().peekable();
    while chars.next_if(|&(_, c)| !wordy(c)).is_some() {}
    let mut start = chars.peek().map_or(0, |&(i, c)| i + c.len_utf8());
    for (i, c) in chars {
        if !wordy(c) {
            break;
        }
        start = i;
    }
    start
}

/// The end of the word after byte `at` of `s`: on over what isn't a word, then over the word.
pub(crate) fn word_end(s: &str, at: usize) -> usize {
    let mut chars = s[at..].char_indices().peekable();
    while chars.next_if(|&(_, c)| !wordy(c)).is_some() {}
    let mut end = chars.peek().map_or(s.len() - at, |&(i, _)| i);
    for (i, c) in chars {
        if !wordy(c) {
            break;
        }
        end = i + c.len_utf8();
    }
    at + end
}

/// `at`, moved back to a char boundary of `s` and into it.
fn floor(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Where byte `at` of a text box's text is laid out, in pixels from the box's padding edge, and where its text
/// ends; both 0 when it has no text.
fn text_x(layout: &LayoutResult, inner: NodeId, at: usize) -> (f32, f32) {
    let Some(left) = layout.box_of(inner).map(|b| b.padding_box().x) else {
        return (0.0, 0.0);
    };
    let Some(t) = layout.texts.iter().find(|t| t.owner == inner) else {
        return (0.0, 0.0);
    };
    let p = &t.paragraph;
    let (mut x, mut end) = (None, 0.0f32);
    for line in &p.lines {
        let shift = t.rect.x + t.shift(line) - left;
        for g in &p.glyphs[line.glyphs.clone()] {
            if x.is_none() && g.cluster as usize >= at {
                x = Some(g.x + shift);
            }
            end = end.max(g.x + shift + g.advance);
        }
    }
    (x.unwrap_or(end), end)
}

/// The byte of a text box's text nearest `x` pixels from its padding edge, at a character's start or the end.
fn text_at(layout: &LayoutResult, inner: NodeId, x: f32) -> usize {
    let Some(left) = layout.box_of(inner).map(|b| b.padding_box().x) else {
        return 0;
    };
    let Some(t) = layout.texts.iter().find(|t| t.owner == inner) else {
        return 0;
    };
    let p = &t.paragraph;
    for line in &p.lines {
        let shift = t.rect.x + t.shift(line) - left;
        for g in &p.glyphs[line.glyphs.clone()] {
            if x < g.x + shift + 0.5 * g.advance {
                return g.cluster as usize;
            }
        }
    }
    t.content.text.len()
}

/// The warning for an `input` whose `type` isn't a text one, in `source`, or `None` for a text field.
pub(crate) fn planned_type(tree: &Tree, node: NodeId, type_name: Atom, source: SourceId) -> Option<Diagnostic> {
    let a = tree.element(node)?.attr(type_name)?;
    let t = a.value.trim();
    if TEXT_TYPES
        .iter()
        .chain(CONTROL_TYPES)
        .any(|n| t.eq_ignore_ascii_case(n))
    {
        return None;
    }
    let d = Diagnostic::warning(
        "planned-input-type",
        source,
        a.value_span,
        format!(
            "`type=\"{}\"` is planned; the input is a text field until then",
            a.value.as_str()
        ),
    )
    .with_help(format!(
        "Sprig's inputs are text fields ({}) and controls ({})",
        TEXT_TYPES.join(", "),
        CONTROL_TYPES.join(", ")
    ));
    Some(d)
}

impl Document {
    /// Gives each `input` element in `root`'s subtree its anonymous content, when the page is read or nodes are
    /// added: a checkbox, radio button or slider its control's boxes (see [`crate::controls`]), the rest a text
    /// field's. An `input` whose `type` is neither is a warning (when `report`: markup added later is checked
    /// before it joins the page, where its spans still point into it), and a text field until that type is
    /// built.
    pub(crate) fn find_fields(&mut self, root: NodeId, report: bool) {
        self.find_selects(root);
        self.find_areas(root);
        let Some(tag) = self.atoms.get("input") else { return };
        let inputs: Vec<NodeId> = self
            .tree
            .descendants(root)
            .filter(|&n| self.tree.element(n).is_some_and(|e| e.tag == tag))
            .collect();
        let type_name = self.atoms.intern("type");
        for node in inputs {
            // An input is empty but for what's made here, so a copy of one holds copies of its boxes: they're
            // made afresh. The subtree hasn't joined the page yet, so nothing else knows them.
            while let Some(c) = self.tree.node(node).first_child() {
                self.tree.remove(c);
            }
            if let Some(kind) = Kind::of(self.attr(node, "type")) {
                self.make_control(node, kind);
                continue;
            }
            if report && let Some(d) = planned_type(&self.tree, node, type_name, self.page) {
                self.parse_diagnostics.push(d);
            }
            let inner = self.new_element(node, "sprig-text", &[]);
            let text = self.tree.create(NodeKind::Text("".into()), Span::default());
            self.tree.append(inner, text);
            let mut value = String::new();
            push_clean(&mut value, self.attr(node, "value").unwrap_or(""), usize::MAX, false);
            self.fields.list.push(Field::new(node, inner, text, value, false));
            let i = self.fields.list.len() - 1;
            self.read_type(i);
            self.refresh(i);
        }
    }

    /// Makes an element with attributes, appended to `parent`. The caller marks the tree restructured.
    pub(crate) fn new_element(&mut self, parent: NodeId, tag: &str, attrs: &[(&str, &str)]) -> NodeId {
        let node = self.build_element(tag, attrs);
        self.tree.append(parent, node);
        node
    }

    /// Lets go of the fields, edits and keyboards that nodes removed from the tree were part of.
    pub(crate) fn forget_fields(&mut self) {
        let tree = &self.tree;
        let live = |n: NodeId| tree.get(n).is_some();
        self.fields
            .list
            .retain(|f| live(f.node) && live(f.inner) && live(f.text));
        self.fields.areas = self.fields.list.iter().filter(|f| f.multiline).count();
        let list = &self.fields.list;
        for e in &mut self.fields.edits {
            if e.is_some_and(|s| !list.iter().any(|f| f.node == s.field)) {
                *e = None;
            }
        }
        for k in &mut self.fields.keyboards {
            match k {
                Some(board) if live(board.root) => board.keys.retain(|key| live(key.node) && live(key.label)),
                _ => *k = None,
            }
        }
        self.forget_controls();
        self.forget_selects();
    }

    fn field_index(&self, node: NodeId) -> Option<usize> {
        self.fields.list.iter().position(|f| f.node == node)
    }

    fn read_type(&mut self, i: usize) {
        let node = self.fields.list[i].node;
        self.fields.list[i].password = self
            .attr(node, "type")
            .is_some_and(|t| t.eq_ignore_ascii_case("password"));
    }

    /// Shows field `i`'s value, or its placeholder (`:placeholder-shown`) when the value is empty.
    fn refresh(&mut self, i: usize) {
        let mut shown = std::mem::take(&mut self.fields.shown);
        shown.clear();
        let f = &self.fields.list[i];
        let (node, text) = (f.node, f.text);
        let composing = f.preedit.user.is_some();
        let placeholder = (f.value.is_empty() && !composing)
            .then(|| self.attr(node, "placeholder"))
            .flatten();
        let shows_placeholder = placeholder.is_some();
        if let Some(p) = placeholder {
            shown.push_str(p);
        } else if f.password {
            shown.extend(f.value.chars().map(|_| DOT));
        } else if composing {
            let at = f.preedit.at;
            shown.push_str(&f.value[..at]);
            shown.push_str(&f.preedit.text);
            shown.push_str(&f.value[at..]);
        } else {
            shown.push_str(&f.value);
        }
        self.set_text(text, &shown);
        self.fields.shown = shown;
        self.set_state(node, ElementState::PLACEHOLDER_SHOWN, shows_placeholder);
    }

    /// Where byte `at` of field `f`'s value is in what it shows: a composition shown at `at` comes after it.
    fn shown_at(f: &Field, at: usize) -> usize {
        if f.value.is_empty() {
            0
        } else if f.password {
            f.value[..at].chars().count() * DOT.len_utf8()
        } else if f.preedit.user.is_some() && at > f.preedit.at {
            at + f.preedit.text.len()
        } else {
            at
        }
    }

    /// The byte of field `f`'s value at byte `at` of what it shows: in a composition, where it's shown.
    fn value_at(f: &Field, at: usize) -> usize {
        let p = &f.preedit;
        if f.value.is_empty() {
            0
        } else if f.password {
            let n = at / DOT.len_utf8();
            f.value.char_indices().nth(n).map_or(f.value.len(), |(i, _)| i)
        } else if p.user.is_some() && at > p.at {
            floor(&f.value, at.saturating_sub(p.text.len()).max(p.at))
        } else {
            floor(&f.value, at)
        }
    }

    /// Takes in a change to an attribute of a field.
    pub(crate) fn field_attr_changed(&mut self, node: NodeId, name: &str) {
        if name == "type" && self.input_changes_kind(node) {
            self.remake_input(node);
            return;
        }
        if self.control_kind(node).is_some() {
            self.control_attr_changed(node, name);
            return;
        }
        let Some(i) = self.field_index(node) else { return };
        match name {
            "value" => {
                let v = self.attr(node, "value").unwrap_or("").to_owned();
                self.set_value(node, &v);
            }
            "placeholder" => self.refresh(i),
            "type" => {
                self.read_type(i);
                self.refresh(i);
            }
            _ => {}
        }
    }

    /// Whether input `node`'s `type` now says it's another kind of input than it was made: a text field that's
    /// now a control, a control that's now a text field or another control.
    fn input_changes_kind(&self, node: NodeId) -> bool {
        let now = Kind::of(self.attr(node, "type"));
        match self.control_kind(node) {
            Some(was) => now != Some(was),
            None => now.is_some() && self.field_index(node).is_some(),
        }
    }

    /// Makes input `node` afresh as what its `type` says, when that's another kind of input than it was.
    fn remake_input(&mut self, node: NodeId) {
        let children: Vec<NodeId> = self.tree.children(node).collect();
        for c in children {
            let _ = self.remove(c);
        }
        self.drop_control(node);
        self.fields.list.retain(|f| f.node != node);
        self.forget_fields();
        self.find_fields(node, false);
        let made: Vec<NodeId> = self.tree.children(node).collect();
        for c in made {
            self.added(node, c, false);
        }
        self.restructured();
    }

    /// Whether `node` is a text field: a `textarea`, or an `input` that isn't a checkbox, radio button or slider.
    pub fn is_text_field(&self, node: NodeId) -> bool {
        self.field_index(node).is_some()
    }

    /// A text field's value, as typed; a slider's number as text (`"50"`, `"0.3"`); a checkbox's or radio
    /// button's `value` attribute, or `on` without one (whether it's checked is [`Document::checked`]).
    pub fn value(&self, field: NodeId) -> Option<&str> {
        self.fields
            .list
            .iter()
            .find(|f| f.node == field)
            .map(|f| f.value.as_str())
            .or_else(|| self.control_value(field))
            .or_else(|| self.select_value(field))
    }

    /// Replaces a text field's value, as a script would (control characters but a text area's line breaks and
    /// tabs are left out, and `maxlength` isn't applied), moving the caret of every user editing it to the end. A slider's value is fitted to its `min`,
    /// `max` and `step` (text that isn't a number is its default, halfway). Returns whether it changed.
    pub fn set_value(&mut self, field: NodeId, value: &str) -> bool {
        let Some(i) = self.field_index(field) else {
            if let Some(changed) = self.set_select_value(field, value) {
                return changed;
            }
            return self.set_control_value_of(field, value);
        };
        let mut clean = String::with_capacity(value.len());
        push_clean(&mut clean, value, usize::MAX, self.fields.list[i].multiline);
        self.fields.list[i].dirty = true;
        if self.fields.list[i].value == clean {
            return false;
        }
        let end = clean.len();
        self.fields.list[i].preedit.user = None;
        self.fields.list[i].value = clean;
        for e in self.fields.edits.iter_mut().flatten().filter(|e| e.field == field) {
            e.anchor = end;
            e.caret = end;
        }
        self.refresh(i);
        true
    }

    /// The field `user` is editing: the one they focused, kept while they type on their on-screen keyboard. A
    /// host showing the system keyboard shows it while this is `Some`.
    pub fn editing(&self, user: User) -> Option<NodeId> {
        self.fields.edits[user.index()].map(|e| e.field)
    }

    /// `user`'s caret and selection in the field they're editing.
    pub fn selection(&self, user: User) -> Option<Selection> {
        self.fields.edits[user.index()]
    }

    /// The text `user` has selected, for a host's copy.
    pub fn selected_text(&self, user: User) -> Option<&str> {
        let e = self.fields.edits[user.index()]?;
        let f = &self.fields.list[self.field_index(e.field)?];
        let r = e.range();
        (!r.is_empty() && !f.password).then(|| &f.value[r])
    }

    /// Moves `user`'s selection in the field they're editing: from byte `anchor` to the caret at byte `caret`
    /// (each moved back to a character's start, and into the value). Returns whether it moved.
    pub fn select(&mut self, user: User, anchor: usize, caret: usize) -> bool {
        let Some(e) = self.fields.edits[user.index()] else {
            return false;
        };
        let Some(i) = self.field_index(e.field) else {
            return false;
        };
        let v = &self.fields.list[i].value;
        let (anchor, caret) = (floor(v, anchor), floor(v, caret));
        if (anchor, caret) != (e.anchor, e.caret) {
            self.end_compose(user);
            self.fields.list[i].reveal = true;
        }
        self.fields.list[i].follow = Some(user);
        let new = Selection { anchor, caret, ..e };
        self.fields.edits[user.index()] = Some(new);
        new != e
    }

    /// Types `text` into the field `user` is editing, over their selection, as a keyboard's characters or a
    /// paste would: control characters (line breaks among them, but in a text area) are left out, and no more
    /// than `maxlength`
    /// characters are taken. Other users' carets in the field keep their place in the text. Returns whether the
    /// value changed.
    pub fn insert_text(&mut self, user: User, text: &str) -> bool {
        let Some(e) = self.fields.edits[user.index()] else {
            return false;
        };
        self.replace(user, e.range(), text)
    }

    /// Replaces bytes `at` of the value of the field `user` is editing with `text`; see
    /// [`Document::insert_text`].
    fn replace(&mut self, user: User, at: Range<usize>, text: &str) -> bool {
        let Some(e) = self.fields.edits[user.index()] else {
            return false;
        };
        let Some(i) = self.field_index(e.field) else {
            return false;
        };
        let max = self
            .attr(e.field, "maxlength")
            .and_then(|m| m.trim().parse::<usize>().ok());
        let mut shown = std::mem::take(&mut self.fields.shown);
        shown.clear();
        let f = &mut self.fields.list[i];
        let room = max.map_or(usize::MAX, |m| {
            m.saturating_sub(f.value.chars().count() - f.value[at.clone()].chars().count())
        });
        push_clean(&mut shown, text, room, f.multiline);
        if at.is_empty() && shown.is_empty() {
            self.fields.shown = shown;
            return false;
        }
        // An edit of the composing user's own ends their composition; another's moves it with the text.
        if f.preedit.user == Some(user) {
            f.preedit.user = None;
        }
        f.value.replace_range(at.clone(), &shown);
        f.follow = Some(user);
        (f.dirty, f.reveal) = (true, true);
        let end = at.start + shown.len();
        let moved = |c: usize| {
            if c >= at.end {
                c - at.len() + shown.len()
            } else {
                c.min(at.start)
            }
        };
        if f.preedit.user.is_some() {
            f.preedit.at = moved(f.preedit.at);
        }
        for (u, edit) in self.fields.edits.iter_mut().enumerate() {
            let Some(o) = edit.as_mut().filter(|o| o.field == e.field) else {
                continue;
            };
            if u == user.index() {
                (o.anchor, o.caret) = (end, end);
            } else {
                (o.anchor, o.caret) = (moved(o.anchor), moved(o.caret));
            }
        }
        self.fields.shown = shown;
        self.refresh(i);
        true
    }

    /// Takes in `user`'s focus moving to `to`: into a field it starts editing there, with the caret at the end;
    /// out of one it stops, closing their on-screen keyboard. Into their own open keyboard, they go on editing.
    pub(crate) fn focus_moved(&mut self, user: User, to: Option<NodeId>) {
        let u = user.index();
        let in_keyboard = |k: &Option<Keyboard>, n: NodeId| k.as_ref().is_some_and(|k| k.open && k.has(n));
        if to.is_some_and(|n| in_keyboard(&self.fields.keyboards[u], n)) {
            return;
        }
        let editing = self.editing(user);
        if editing.is_some() && editing == to {
            return;
        }
        self.show_keyboard(user, false);
        if let Some(field) = editing {
            self.end_compose(user);
            self.fields.edits[u] = None;
            if let Some(m) = self.field_index(field).and_then(|i| self.fields.list[i].marks[u]) {
                self.set_class(m.caret, "on", false);
                for s in std::iter::once(m.selection).chain(m.more.into_iter().flatten()) {
                    self.set_class(s, "on", false);
                }
            }
        }
        let Some(i) = to.and_then(|n| self.field_index(n)) else {
            return;
        };
        let (node, len) = (self.fields.list[i].node, self.fields.list[i].value.len());
        self.fields.edits[u] = Some(Selection {
            field: node,
            anchor: len,
            caret: len,
        });
        self.fields.list[i].follow = Some(user);
        self.fields.list[i].reveal = true;
        let marks = match self.fields.list[i].marks[u] {
            Some(m) => m,
            None => {
                let n = user.number().to_string();
                let inner = self.fields.list[i].inner;
                let selection = self.new_element(inner, "sprig-selection", &[("data-user", &n)]);
                let more = self.more_marks(i, &n);
                let caret = self.new_element(inner, "sprig-caret", &[("data-user", &n)]);
                self.restructured();
                let m = Marks { caret, selection, more };
                self.fields.list[i].marks[u] = Some(m);
                m
            }
        };
        self.set_class(marks.caret, "on", true);
        self.wake_carets();
    }

    /// Starts the carets' blink again from now, shown: one that just moved, or came into a field, shows at once,
    /// and blinks off only once it's been still a while. The blink is the user agent's `sprig-caret-blink`
    /// keyframes, which the renderers play; this only moves their start.
    fn wake_carets(&mut self) {
        for u in 0..USER_COUNT {
            let Some(e) = self.fields.edits[u] else { continue };
            if let Some(m) = self.field_index(e.field).and_then(|i| self.fields.list[i].marks[u]) {
                self.animating.restart.push(m.caret);
            }
        }
    }

    /// Places the carets, selections and on-screen keyboards of the users editing fields, from the live frame's
    /// layout. Returns whether any moved, for the update to repaint.
    pub(crate) fn place_marks(&mut self) -> bool {
        let mut moved = false;
        let mut carets = false;
        for u in 0..USER_COUNT {
            let Some(e) = self.fields.edits[u] else { continue };
            // Each field once, with every user's marks in it.
            if self.fields.edits[..u].iter().flatten().any(|o| o.field == e.field) {
                continue;
            }
            if let Some(i) = self.field_index(e.field) {
                let (m, c) = self.place_field(i);
                moved |= m;
                carets |= c;
            }
        }
        if carets {
            self.wake_carets();
        }
        for u in 0..USER_COUNT {
            moved |= self.place_keyboard(u);
        }
        moved
    }

    /// Places field `i`'s marks; returns whether any moved, and whether a caret did.
    fn place_field(&mut self, i: usize) -> (bool, bool) {
        if self.fields.list[i].multiline {
            return self.place_area(i);
        }
        let Some((frame, _)) = self.current.as_ref() else {
            return (false, false);
        };
        let layout = &frame.layout;
        let f = &self.fields.list[i];
        let Some(width) = layout.box_of(f.node).map(|b| b.content_box().w) else {
            return (false, false);
        };
        let mut places: Places = [None; USER_COUNT];
        let mut end = 0.0;
        // A composition: its underline from start to end, and its user's caret at its cursor.
        let p = &f.preedit;
        let mut underline = None;
        if let Some(pu) = p.user {
            let x = |b: usize| text_x(layout, f.inner, b).0;
            let start = Self::shown_at(f, p.at);
            underline = Some((x(start), x(start + p.text.len())));
            let caret = x(start + p.cursor.1);
            let (x0, x1) = (
                x(start + p.cursor.0.min(p.cursor.1)),
                x(start + p.cursor.0.max(p.cursor.1)),
            );
            places[pu.index()] = Some((caret.round(), x0, x1));
        }
        for (u, e) in self.fields.edits.iter().enumerate() {
            let Some(e) = e.filter(|e| e.field == f.node) else {
                continue;
            };
            let at = |b: usize| text_x(layout, f.inner, Self::shown_at(f, b));
            let (caret, text_end) = at(e.caret);
            end = text_end;
            if places[u].is_some() {
                continue;
            }
            let r = e.range();
            let (x0, x1) = if r.is_empty() {
                (caret, caret)
            } else {
                (at(r.start).0, at(r.end).0)
            };
            places[u] = Some((caret.round(), x0, x1));
        }
        // The followed caret in view, with room for it at the end, and no further than the text needs.
        let mut scroll = f.scroll;
        if let Some((c, _, _)) = f.follow.and_then(|u| places[u.index()]) {
            if c + 1.0 - scroll > width {
                scroll = c + 1.0 - width;
            }
            if c < scroll {
                scroll = c;
            }
        }
        let scroll = scroll.min(end + 1.0 - width).max(0.0).round();
        let inner = f.inner;
        let marks = f.marks;
        let mark = f.preedit.mark;
        self.fields.list[i].scroll = scroll;
        let mut moved = self.set_translate(inner, (scroll != 0.0).then_some((-scroll, 0.0)));
        if let Some(m) = mark {
            if let Some((x0, x1)) = underline {
                moved |= self.set_translate(m, Some((x0, 0.0)));
                let style = format!("width: {}px", x1 - x0);
                moved |= self.set_attr(m, "style", Some(&style));
            }
            moved |= self.set_class(m, "on", underline.is_some());
        }
        let mut carets = false;
        for (u, place) in places.iter().enumerate() {
            let Some((caret, x0, x1)) = *place else {
                continue;
            };
            self.fields.list[i].carets[u] = caret - scroll;
            let Some(m) = marks[u] else {
                continue;
            };
            carets |= self.set_translate(m.caret, Some((caret, 0.0)));
            let selected = x1 > x0;
            if selected {
                moved |= self.set_translate(m.selection, Some((x0, 0.0)));
                let style = format!("width: {}px", x1 - x0);
                moved |= self.set_attr(m.selection, "style", Some(&style));
            }
            moved |= self.set_class(m.selection, "on", selected);
        }
        (moved || carets, carets)
    }

    /// Field `field`'s text box `inner` where it's seen, as the pointer is (in a window moved with a translate,
    /// say), but not scrolled: the field's own scroll (the text box's translate) is the caller's to add.
    pub(crate) fn seen_text_rect(&self, field: NodeId, inner: NodeId) -> Option<Rect> {
        let mut rect = self.element_rect(inner)?;
        let (laid, seen) = (self.element_rect(field)?, self.drawn_rect(field)?);
        rect.x += seen.x - laid.x;
        rect.y += seen.y - laid.y;
        Some(rect)
    }

    /// Places user `u`'s open keyboard below the field they're editing, or above it when it doesn't fit below,
    /// within the page.
    fn place_keyboard(&mut self, u: usize) -> bool {
        let Some(k) = self.fields.keyboards[u].as_ref().filter(|k| k.open) else {
            return false;
        };
        let root = k.root;
        let Some(field) = self.fields.edits[u].map(|e| e.field) else {
            return false;
        };
        // Where the field is seen: in a window moved with a translate, say, not where it's laid out.
        let Some(at) = self.drawn_rect(field) else {
            return false;
        };
        let Some((frame, _)) = self.current.as_ref() else {
            return false;
        };
        let Some(r) = frame.layout.box_of(root).map(|b| b.rect) else {
            return false;
        };
        let (page_w, page_h) = (
            frame.layout.size.0.max(frame.viewport.width),
            frame.layout.size.1.max(frame.viewport.height),
        );
        const GAP: f32 = 4.0;
        let x = at.x.min(page_w - r.w).max(0.0);
        let below = at.bottom() + GAP;
        let y = if below + r.h > page_h && at.y - GAP - r.h >= 0.0 {
            at.y - GAP - r.h
        } else {
            below
        };
        self.set_translate(root, Some((x.round(), y.round())))
    }

    /// Whether `user`'s keys can move their focus to `node`: while their on-screen keyboard is open, only to its
    /// keys; otherwise not to any keyboard's.
    pub(crate) fn reachable(&self, user: User, node: NodeId) -> bool {
        match &self.fields.keyboards[user.index()] {
            Some(k) if k.open => k.has(node),
            _ => !self.fields.keyboards.iter().flatten().any(|k| k.has(node)),
        }
    }

    /// Whether `user` may focus `node` at all: not another user's on-screen key.
    pub(crate) fn may_focus(&self, user: User, node: NodeId) -> bool {
        !self
            .fields
            .keyboards
            .iter()
            .enumerate()
            .any(|(u, k)| u != user.index() && k.as_ref().is_some_and(|k| k.has(node)))
    }

    /// Chooses how `user` types into text fields: on the host's keyboard, or on Sprig's on-screen one. Leaving
    /// the on-screen keyboard closes it.
    pub fn set_keyboard_mode(&mut self, user: User, mode: KeyboardMode) {
        self.fields.modes[user.index()] = mode;
        if mode == KeyboardMode::Host {
            self.close_keyboard(user);
        }
    }

    /// How `user` types into text fields.
    pub fn keyboard_mode(&self, user: User) -> KeyboardMode {
        self.fields.modes[user.index()]
    }

    /// Whether `user`'s on-screen keyboard is open.
    pub fn keyboard_open(&self, user: User) -> bool {
        self.fields.keyboards[user.index()].as_ref().is_some_and(|k| k.open)
    }

    /// Opens `user`'s on-screen keyboard by the field they're editing, making it the first time, and moves their
    /// focus to its first letter (with `focus_key`). Returns the key focused, or `None` when they aren't
    /// editing a field.
    pub fn open_keyboard(&mut self, user: User, focus_key: bool) -> Option<NodeId> {
        self.editing(user)?;
        if self.fields.keyboards[user.index()].is_none() {
            self.make_keyboard(user)?;
        }
        self.show_keyboard(user, true);
        let k = self.fields.keyboards[user.index()].as_ref()?;
        let first = k.keys.iter().find(|k| matches!(k.action, Action::Char('q', _)))?.node;
        if focus_key {
            self.move_focus(user, Some(first), FocusFrom::Keyboard);
        }
        Some(first)
    }

    /// Closes `user`'s on-screen keyboard, moving their focus back to the field they're editing if it was on a
    /// key. Returns whether it was open.
    pub fn close_keyboard(&mut self, user: User) -> bool {
        let Some(k) = self.fields.keyboards[user.index()].as_ref().filter(|k| k.open) else {
            return false;
        };
        let on_key = self.focused(user).is_some_and(|n| k.has(n));
        self.show_keyboard(user, false);
        if on_key {
            let field = self.editing(user);
            self.move_focus(user, field, FocusFrom::Keyboard);
        }
        true
    }

    fn show_keyboard(&mut self, user: User, open: bool) {
        let Some(k) = self.fields.keyboards[user.index()].as_mut() else {
            return;
        };
        if k.open == open {
            return;
        }
        k.open = open;
        let root = k.root;
        self.set_class(root, "open", open);
    }

    /// Makes `user`'s on-screen keyboard, closed, as the document element's last child.
    fn make_keyboard(&mut self, user: User) -> Option<()> {
        let html = self
            .tree
            .children(self.tree.root())
            .find(|&n| self.tree.element(n).is_some())?;
        let n = user.number().to_string();
        let root = self.new_element(html, "sprig-keyboard", &[("data-user", &n)]);
        let mut rows: Vec<Vec<Action>> = LETTERS
            .iter()
            .zip(SYMBOLS)
            .map(|(l, s)| l.chars().zip(s.chars()).map(|(l, s)| Action::Char(l, s)).collect())
            .collect();
        rows[3].insert(0, Action::Shift);
        rows[3].push(Action::Backspace);
        rows.push(vec![
            Action::Symbols,
            Action::Char(',', ','),
            Action::Space,
            Action::Char('.', '.'),
            Action::Done,
        ]);
        let mut k = Keyboard {
            root,
            keys: Vec::with_capacity(44),
            open: false,
            shift: false,
            symbols: false,
        };
        for row in rows {
            let r = self.new_element(root, "sprig-keyrow", &[]);
            for action in row {
                let name = match action {
                    Action::Char(c, _) => c.to_string(),
                    Action::Shift => "shift".into(),
                    Action::Symbols => "symbols".into(),
                    Action::Backspace => "backspace".into(),
                    Action::Space => "space".into(),
                    Action::Done => "done".into(),
                };
                let node = self.new_element(r, "sprig-key", &[("tabindex", "0"), ("data-key", &name)]);
                let label = self
                    .tree
                    .create(NodeKind::Text(k.label(action).as_str().into()), Span::default());
                self.tree.append(node, label);
                k.keys.push(OsKey { node, label, action });
            }
        }
        self.fields.keyboards[user.index()] = Some(k);
        self.restructured();
        Some(())
    }

    /// Relabels `user`'s keys for Shift and the page.
    fn relabel(&mut self, user: User) {
        let Some(k) = self.fields.keyboards[user.index()].take() else {
            return;
        };
        for key in &k.keys {
            self.set_text(key.label, &k.label(key.action));
            if key.action == Action::Shift {
                self.set_class(key.node, "on", k.shift);
            }
        }
        self.fields.keyboards[user.index()] = Some(k);
    }

    /// What `user`'s on-screen key `node` does, when it's one and their keyboard is open.
    fn os_key(&self, user: User, node: NodeId) -> Option<Action> {
        let k = self.fields.keyboards[user.index()].as_ref().filter(|k| k.open)?;
        k.keys.iter().find(|k| k.node == node).map(|k| k.action)
    }

    /// Presses one of `user`'s on-screen keys.
    fn press_key(&mut self, user: User, action: Action) -> KeyOutcome {
        let Some(field) = self.editing(user) else {
            return KeyOutcome::Ignored;
        };
        let typed = |d: &mut Document, text: &str| {
            if d.insert_text(user, text) {
                KeyOutcome::Edited(field)
            } else {
                KeyOutcome::Pressed
            }
        };
        let u = user.index();
        match action {
            Action::Char(l, s) => {
                let Some(k) = self.fields.keyboards[u].as_mut() else {
                    return KeyOutcome::Ignored;
                };
                let c = if k.symbols {
                    s
                } else if k.shift {
                    l.to_ascii_uppercase()
                } else {
                    l
                };
                // Shift holds for one letter.
                let was_shifted = std::mem::take(&mut k.shift);
                let out = typed(self, c.encode_utf8(&mut [0; 4]));
                if was_shifted {
                    self.relabel(user);
                }
                out
            }
            Action::Space => typed(self, " "),
            Action::Backspace => self.delete(user, true, field),
            Action::Shift | Action::Symbols => {
                let Some(k) = self.fields.keyboards[u].as_mut() else {
                    return KeyOutcome::Ignored;
                };
                if action == Action::Shift {
                    k.shift = !k.shift;
                } else {
                    k.symbols = !k.symbols;
                    k.shift = false;
                }
                self.relabel(user);
                KeyOutcome::Pressed
            }
            Action::Done => {
                self.close_keyboard(user);
                KeyOutcome::Focused(field)
            }
        }
    }

    /// Deletes `user`'s selection, or else the character before their caret (`back`) or after it.
    fn delete(&mut self, user: User, back: bool, field: NodeId) -> KeyOutcome {
        let Some(e) = self.selection(user) else {
            return KeyOutcome::Ignored;
        };
        let Some(v) = self.value(e.field) else {
            return KeyOutcome::Ignored;
        };
        let r = e.range();
        let at = if !r.is_empty() {
            r
        } else if back {
            prev(v, e.caret)..e.caret
        } else {
            e.caret..next(v, e.caret)
        };
        if self.replace(user, at, "") {
            KeyOutcome::Edited(field)
        } else {
            KeyOutcome::Caret(field)
        }
    }

    /// Activates element `node` for `user`, as a click on it does (from the element clicked, up to what it's
    /// in): a button or link is activated for the host, and an on-screen key of the user's types. A host calls
    /// this when a press of the user's pointer is let go over what it pressed.
    pub fn activate(&mut self, user: User, node: NodeId) -> KeyOutcome {
        let (a, button) = (self.atoms.get("a"), self.atoms.get("button"));
        let href = self.atoms.get("href");
        let mut at = Some(node);
        while let Some(n) = at {
            if let Some(action) = self.os_key(user, n) {
                return self.press_key(user, action);
            }
            if let Some(out) = self.activate_select(user, n) {
                return out;
            }
            if let Some(out) = self.activate_control(n) {
                return out;
            }
            if let Some(e) = self.tree.element(n) {
                let tag = Some(e.tag);
                if (tag == button || (tag == a && href.is_some_and(|h| e.attr(h).is_some()))) && self.is_focusable(n) {
                    return KeyOutcome::Activated(n);
                }
            }
            at = self.tree.node(n).parent();
        }
        KeyOutcome::Ignored
    }

    /// Takes a press of `user`'s pointer at a point on the field they just focused there: puts their caret at
    /// the nearest character boundary, and opens their on-screen keyboard if they type on it.
    pub(crate) fn pointer_in_field(&mut self, user: User, field: NodeId, x: f32, y: f32) {
        let Some(at) = self.field_byte_at(field, x, y) else {
            return;
        };
        self.select(user, at, at);
        if self.keyboard_mode(user) == KeyboardMode::OnScreen {
            self.open_keyboard(user, false);
        }
    }

    /// Takes `user`'s pointer dragging over the field they pressed it in: their selection runs from where it went
    /// down to the nearest character boundary by `x`. Returns whether it moved.
    pub(crate) fn pointer_drag_in_field(&mut self, user: User, field: NodeId, x: f32, y: f32) -> bool {
        let Some(e) = self.selection(user).filter(|e| e.field == field) else {
            return false;
        };
        let Some(at) = self.field_byte_at(field, x, y) else {
            return false;
        };
        self.select(user, e.anchor, at)
    }

    /// Selects the word at `user`'s caret in the field they're editing (a double click), or the whole value
    /// (`all`, a triple click).
    pub(crate) fn select_word(&mut self, user: User, all: bool) -> bool {
        let Some(e) = self.selection(user) else { return false };
        let Some(v) = self.value(e.field) else { return false };
        let (start, end) = if all {
            (0, v.len())
        } else {
            let end = word_end(v, e.caret);
            (word_start(v, end), end)
        };
        self.select(user, start, end)
    }

    /// The byte of text field `field`'s value nearest page point (`x`, `y`), at a character's start or the end.
    fn field_byte_at(&self, field: NodeId, x: f32, y: f32) -> Option<usize> {
        let i = self.field_index(field)?;
        let inner = self.fields.list[i].inner;
        let rect = self.element_rect(inner)?;
        // The point as the field is laid out: one in a moved window is where it's seen.
        let (x, y) = self.to_layout(field, x, y)?;
        if self.fields.list[i].multiline {
            return self.area_byte_at(i, x - rect.x, y - rect.y);
        }
        let (frame, _) = self.current.as_ref()?;
        let f = &self.fields.list[i];
        Some(Self::value_at(f, text_at(&frame.layout, inner, x - rect.x + f.scroll)))
    }

    /// What a key of `user`'s does to the field they're editing or their on-screen keyboard, if anything.
    pub(crate) fn field_key(&mut self, user: User, key: Key, shift: bool) -> Option<KeyOutcome> {
        self.field_key_on(user, key, shift, false)
    }

    /// What a key of `user`'s real keyboard does while their on-screen keyboard is open: it acts on the field
    /// they're editing, as it would with no on-screen keyboard, and the on-screen keyboard's focus stays on its
    /// key for their gamepad. Enter submits; Escape closes the on-screen keyboard, and Tab closes it and moves
    /// on (`None`: as Tab does). Its characters come in as [`crate::Input::Text`].
    pub(crate) fn typed_key(&mut self, user: User, key: Key, shift: bool) -> Option<KeyOutcome> {
        let field = self.editing(user)?;
        match key {
            Key::Tab => {
                self.close_keyboard(user);
                None
            }
            Key::Escape => {
                self.close_keyboard(user);
                Some(KeyOutcome::Focused(field))
            }
            Key::Enter if self.is_area(field) => Some(self.type_line_break(user, field)),
            Key::Enter => Some(KeyOutcome::Submitted(field)),
            Key::Up | Key::Down if self.is_area(field) => self.field_key_on(user, key, shift, true),
            Key::Space | Key::Up | Key::Down => Some(KeyOutcome::Caret(field)),
            Key::PageUp | Key::PageDown => None,
            _ => self.field_key_on(user, key, shift, true),
        }
    }

    /// [`Document::field_key`], or with `typed`, [`Document::typed_key`]'s keys that act on the field as if it
    /// had the focus.
    fn field_key_on(&mut self, user: User, key: Key, shift: bool, typed: bool) -> Option<KeyOutcome> {
        let focused = self.focused(user);
        if !typed && let Some(action) = focused.and_then(|n| self.os_key(user, n)) {
            match key {
                Key::Enter | Key::Space => return Some(self.press_key(user, action)),
                _ => {}
            }
        }
        let e = self.selection(user)?;
        let field = e.field;
        if key == Key::Escape {
            return self.close_keyboard(user).then_some(KeyOutcome::Focused(field));
        }
        let area = self.field_index(field).filter(|&i| self.fields.list[i].multiline);
        let v = self.value(field)?;
        let (len, r, on_field) = (v.len(), e.range(), typed || focused == Some(field));
        let to = |caret: usize| (if shift { e.anchor } else { caret }, caret);
        let (anchor, caret) = match key {
            // A line up or down; on the first or last line, to the text's start or end, and from there the focus
            // moves on.
            Key::Up | Key::Down if on_field && area.is_some() => {
                let (i, down) = (area.expect("a text area"), key == Key::Down);
                match self.area_vertical(i, e.caret, down) {
                    Some(c) => to(c),
                    None if e.caret != if down { len } else { 0 } => to(if down { len } else { 0 }),
                    None => return None,
                }
            }
            Key::Home | Key::End if on_field && area.is_some() => {
                to(self.area_line_edge(area.expect("a text area"), e.caret, key == Key::End))
            }
            Key::Left | Key::Right if on_field => {
                let left = key == Key::Left;
                to(match (shift, r.is_empty(), left) {
                    (false, false, true) => r.start,
                    (false, false, false) => r.end,
                    (_, _, true) => prev(v, e.caret),
                    (_, _, false) => next(v, e.caret),
                })
            }
            Key::WordLeft if on_field => to(if shift || r.is_empty() {
                word_start(v, e.caret)
            } else {
                r.start
            }),
            Key::WordRight if on_field => to(if shift || r.is_empty() {
                word_end(v, e.caret)
            } else {
                r.end
            }),
            Key::Home if on_field => to(0),
            Key::End if on_field => to(len),
            Key::SelectAll => (0, len),
            Key::Backspace | Key::Delete => return Some(self.delete(user, key == Key::Backspace, field)),
            Key::BackspaceWord | Key::DeleteWord => {
                let at = if !r.is_empty() {
                    r
                } else if key == Key::BackspaceWord {
                    word_start(v, e.caret)..e.caret
                } else {
                    e.caret..word_end(v, e.caret)
                };
                return Some(if self.replace(user, at, "") {
                    KeyOutcome::Edited(field)
                } else {
                    KeyOutcome::Caret(field)
                });
            }
            Key::Copy | Key::Cut => {
                // A password isn't copied; nor is nothing.
                let i = self.field_index(field)?;
                if r.is_empty() || self.fields.list[i].password {
                    return Some(KeyOutcome::Caret(field));
                }
                let copied = &mut self.input.copied;
                copied.clear();
                copied.push_str(&self.fields.list[i].value[r.clone()]);
                self.send_copied();
                if key == Key::Copy {
                    return Some(KeyOutcome::Copied(field));
                }
                self.replace(user, r, "");
                return Some(KeyOutcome::Cut(field));
            }
            Key::Paste => return Some(self.paste_from_clipboard(user, field)),
            Key::Enter if on_field && area.is_some() && self.keyboard_mode(user) == KeyboardMode::Host => {
                return Some(self.type_line_break(user, field));
            }
            Key::Enter if on_field => {
                return Some(match self.keyboard_mode(user) {
                    KeyboardMode::Host => KeyOutcome::Submitted(field),
                    KeyboardMode::OnScreen => self
                        .open_keyboard(user, true)
                        .map_or(KeyOutcome::Ignored, KeyOutcome::Focused),
                });
            }
            _ => return None,
        };
        self.select(user, anchor, caret);
        Some(KeyOutcome::Caret(field))
    }
}

/// Appends `text` to `out` without its control characters, and no more than `room` characters of it. With
/// `lines` (a text area's), line breaks and tabs stay, each `\r\n` or `\r` a `\n`.
fn push_clean(out: &mut String, text: &str, room: usize, lines: bool) {
    if !lines {
        out.extend(text.chars().filter(|c| !c.is_control()).take(room));
        return;
    }
    let mut chars = text.chars().peekable();
    let mut taken = 0;
    while let Some(c) = chars.next() {
        if taken == room {
            break;
        }
        let c = match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                '\n'
            }
            '\n' | '\t' => c,
            c if c.is_control() => continue,
            c => c,
        };
        out.push(c);
        taken += 1;
    }
}

/// Two updates' damage as one.
pub(crate) fn join(a: Damage, b: Damage) -> Damage {
    match (a, b) {
        (Damage::Full, _) | (_, Damage::Full) => Damage::Full,
        (Damage::None, d) | (d, Damage::None) => d,
        // What changed after a splice is in the list as it is now; what changed before one isn't.
        (Damage::Splice(mut s), Damage::Paint(b)) => {
            s.change(&b);
            Damage::Splice(s)
        }
        (Damage::Paint(_) | Damage::Splice(_), Damage::Splice(_)) => Damage::Full,
        (Damage::Paint(mut a), Damage::Paint(b)) => {
            a.extend(b);
            a.sort_by_key(|r| r.start);
            let mut out: Vec<Range<usize>> = Vec::with_capacity(a.len());
            for r in a {
                match out.last_mut() {
                    Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                    _ => out.push(r),
                }
            }
            Damage::Paint(out)
        }
    }
}

mod area;
mod compose;
mod lines;
#[cfg(test)]
mod tests;
