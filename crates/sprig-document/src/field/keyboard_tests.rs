//! Keyboard hints, and the on-screen keyboard's layouts, Enter key and Shift following them.

use super::tests::{has_class, id, step};
use super::*;
use crate::focus::{FocusFrom, Key};

const P1: User = User::FIRST;

const FIELDS: &str = r#"<html><head><style>
    body { margin: 0; font-size: 14px }
    input, textarea { display: block; margin: 4px; width: 200px }
</style></head><body>
    <form autocapitalize="words" spellcheck="false">
        <input id="name">
        <input id="mail" type="email" enterkeyhint="next">
    </form>
    <input id="pin" type="password" inputmode="numeric" enterkeyhint="go">
    <input id="amount" inputmode="decimal" enterkeyhint="previous">
    <input id="count" type="number">
    <input id="phone" type="tel">
    <input id="site" type="url" autocorrect="on">
    <input id="find" type="search" autocapitalize="characters">
    <input id="pad" inputmode="none">
    <textarea id="note" autocapitalize="sentences" enterkeyhint="enter"></textarea>
</body></html>"#;

fn hints(doc: &Document, name: &str) -> TextInputHints {
    doc.input_hints_of(id(doc, name)).unwrap()
}

/// The keys of `user`'s keyboard, row by row, as their `data-key`s.
fn rows(doc: &Document, user: User) -> Vec<Vec<String>> {
    let k = doc.fields.keyboards[user.index()].as_ref().unwrap();
    k.rows
        .iter()
        .map(|r| {
            doc.tree()
                .children(r.node)
                .map(|n| doc.attr(n, "data-key").unwrap().to_owned())
                .collect()
        })
        .collect()
}

/// `user`'s on-screen key `name` (its `data-key`).
fn key(doc: &Document, user: User, name: &str) -> NodeId {
    let k = doc.fields.keyboards[user.index()].as_ref().unwrap();
    k.keys()
        .find(|k| doc.attr(k.node, "data-key") == Some(name))
        .unwrap_or_else(|| panic!("no key {name}"))
        .node
}

/// What on-screen key `node` says.
fn label(doc: &Document, node: NodeId) -> String {
    let k = doc
        .fields
        .keyboards
        .iter()
        .flatten()
        .flat_map(|k| k.keys())
        .find(|k| k.node == node)
        .unwrap();
    doc.tree().node(k.label).text().unwrap().to_owned()
}

fn keyboard_attr<'a>(doc: &'a Document, user: User, name: &str) -> Option<&'a str> {
    doc.attr(doc.fields.keyboards[user.index()].as_ref()?.root, name)
}

/// Each field's hints come from its `inputmode`, else its `type`; `enterkeyhint`; `autocapitalize` and
/// `autocorrect` from it or its form, and `spellcheck` from around it.
#[test]
fn hints_follow_the_attributes_as_browsers_read_them() {
    let doc = Document::from_html("fields.html", FIELDS);
    let name = hints(&doc, "name");
    assert_eq!(
        name,
        TextInputHints {
            mode: InputMode::Text,
            enter: EnterKey::Default,
            capitalize: Capitalize::Words,
            autocorrect: false,
            multiline: false,
            secret: false,
        },
        "from the form"
    );
    let mail = hints(&doc, "mail");
    assert_eq!(
        (mail.mode, mail.enter, mail.capitalize),
        (InputMode::Email, EnterKey::Next, Capitalize::Default),
        "a form's autocapitalize doesn't reach an address"
    );
    let pin = hints(&doc, "pin");
    assert_eq!(
        (pin.mode, pin.enter, pin.secret, pin.autocorrect),
        (InputMode::Numeric, EnterKey::Go, true, false)
    );
    assert_eq!(hints(&doc, "amount").mode, InputMode::Decimal);
    assert_eq!(hints(&doc, "count").mode, InputMode::Number);
    assert_eq!(hints(&doc, "phone").mode, InputMode::Tel);
    let site = hints(&doc, "site");
    assert_eq!((site.mode, site.autocorrect), (InputMode::Url, true));
    let find = hints(&doc, "find");
    assert_eq!(
        (find.mode, find.capitalize, find.autocorrect),
        (InputMode::Search, Capitalize::Characters, true)
    );
    assert_eq!(hints(&doc, "pad").mode, InputMode::None);
    let note = hints(&doc, "note");
    assert_eq!(
        (note.multiline, note.capitalize, note.enter),
        (true, Capitalize::Sentences, EnterKey::Enter)
    );
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    // Not a text field: no hints.
    assert_eq!(doc.input_hints_of(doc.body().unwrap()), None);
}

/// Hints set from code are attributes, and read back the same.
#[test]
fn hints_set_from_code_read_back() {
    let mut doc = Document::from_html("fields.html", FIELDS);
    let name = id(&doc, "amount");
    for h in [
        TextInputHints {
            mode: InputMode::Number,
            enter: EnterKey::Send,
            capitalize: Capitalize::None,
            autocorrect: true,
            multiline: false,
            secret: false,
        },
        TextInputHints {
            mode: InputMode::Tel,
            secret: true,
            ..TextInputHints::default()
        },
        TextInputHints {
            mode: InputMode::Url,
            capitalize: Capitalize::Sentences,
            ..TextInputHints::default()
        },
    ] {
        assert!(doc.set_input_hints(name, h));
        assert_eq!(doc.input_hints_of(name), Some(h));
        assert!(!doc.set_input_hints(name, h), "nothing more to change");
    }
    assert_eq!(doc.attr(name, "type"), None, "neither a password nor a number now");
    // Within a form that says otherwise.
    let name = id(&doc, "name");
    let h = TextInputHints {
        autocorrect: true,
        capitalize: Capitalize::None,
        ..TextInputHints::default()
    };
    assert!(doc.set_input_hints(name, h));
    assert_eq!(doc.input_hints_of(name), Some(h));
    assert_eq!(doc.attr(name, "autocorrect"), Some("on"));
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
}

/// A value Sprig doesn't know, or a hint where nothing reads it, is a warning: in markup, in markup inserted
/// later, and set from code (once).
#[test]
fn unknown_hints_are_warnings() {
    let mut doc = Document::from_html(
        "bad.html",
        r#"<input id="a" inputmode="number"><input enterkeyhint="sned"><p inputmode="text" autocapitalize="words"></p>"#,
    );
    let codes = |doc: &Document| -> Vec<(&'static str, String)> {
        doc.diagnostics()
            .into_iter()
            .map(|d| (d.code, d.help.unwrap_or_default()))
            .collect()
    };
    let found = codes(&doc);
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(
        found[0].0 == "unknown-input-hint" && found[0].1.contains("`numeric`"),
        "{found:?}"
    );
    assert!(
        found[1].0 == "unknown-input-hint" && found[1].1.contains("did you mean `send`"),
        "{found:?}"
    );
    assert!(found[2..].iter().all(|f| f.0 == "unused-input-hint"), "{found:?}");
    // The field takes its keyboard from its type, until then.
    let a = id(&doc, "a");
    assert_eq!(doc.input_hints_of(a).unwrap().mode, InputMode::Text);
    // From code.
    doc.set_attr(a, "inputmode", Some("digits"));
    doc.set_attr(a, "inputmode", Some("text"));
    doc.set_attr(a, "inputmode", Some("digits"));
    assert_eq!(codes(&doc).len(), 5);
    let text = doc.render_diagnostics(&doc.diagnostics());
    assert!(text.contains("inputmode=\"digits\""), "{text}");
    // Inserted markup.
    let root = doc.tree().root();
    doc.insert_html(root, None, r#"<input autocapitalize="loud">"#).unwrap();
    assert_eq!(codes(&doc).len(), 6);
}

/// Each mode gets its own keys, made afresh only where its rows differ, and `data-mode` says which; a field
/// that wants none opens none, and Enter there acts as on the host's keyboard.
#[test]
fn the_keyboard_lays_itself_out_for_each_field() {
    let mut doc = Document::from_html("fields.html", FIELDS);
    step(&mut doc, |_| ());
    doc.set_keyboard_mode(P1, KeyboardMode::OnScreen);
    let open = |doc: &mut Document, name: &str| {
        let f = id(doc, name);
        step(doc, |d| d.focus(P1, Some(f), FocusFrom::Keyboard));
        step(doc, |d| d.key_down(P1, Key::Enter, false))
    };
    let pad = |last: &[&str]| {
        let mut r: Vec<Vec<String>> = ["123", "456", "789"]
            .iter()
            .map(|s| s.chars().map(String::from).collect())
            .collect();
        r.push(last.iter().map(|s| s.to_string()).collect());
        r
    };
    let KeyOutcome::Focused(one) = open(&mut doc, "pin") else {
        panic!("Enter didn't open the keyboard")
    };
    assert_eq!(doc.attr(one, "data-key"), Some("1"), "a pad's focus starts on 1");
    assert_eq!(keyboard_attr(&doc, P1, "data-mode"), Some("numeric"));
    assert_eq!(rows(&doc, P1), pad(&["enter", "0", "backspace"]));
    assert_eq!(label(&doc, key(&doc, P1, "enter")), "Go");
    for k in ["4", "2"] {
        let n = key(&doc, P1, k);
        step(&mut doc, |d| d.activate(P1, n));
    }
    assert_eq!(doc.value(id(&doc, "pin")), Some("42"));

    let mut decimal = pad(&[".", "0", "backspace"]);
    decimal.push(vec!["enter".into()]);
    open(&mut doc, "amount");
    assert_eq!(rows(&doc, P1), decimal);
    let mut number = pad(&[".", "0", "backspace"]);
    number.push(vec!["-".into(), "enter".into()]);
    open(&mut doc, "count");
    assert_eq!(rows(&doc, P1), number);
    let mut tel = pad(&["*", "0", "#"]);
    tel.push(vec!["+".into(), "backspace".into(), "enter".into()]);
    open(&mut doc, "phone");
    assert_eq!(rows(&doc, P1), tel);

    // Letters: only the bottom row differs between text, email and an address.
    let KeyOutcome::Focused(q) = open(&mut doc, "name") else {
        panic!("Enter didn't open the keyboard")
    };
    assert_eq!(doc.attr(q, "data-key"), Some("q"));
    let r = rows(&doc, P1);
    assert_eq!(r.len(), 5);
    assert_eq!(r[4], ["symbols", ",", "space", ".", "enter"]);
    let kept = doc.fields.keyboards[0].as_ref().unwrap().rows[1].node;
    open(&mut doc, "mail");
    assert_eq!(rows(&doc, P1)[4], ["symbols", "@", "space", ".", "enter"]);
    assert_eq!(
        doc.fields.keyboards[0].as_ref().unwrap().rows[1].node,
        kept,
        "the letters stay"
    );
    open(&mut doc, "site");
    assert_eq!(rows(&doc, P1)[4], ["symbols", "/", ".com", ".", "enter"]);
    assert_eq!(keyboard_attr(&doc, P1, "data-mode"), Some("url"));
    let com = key(&doc, P1, ".com");
    step(&mut doc, |d| d.activate(P1, com));
    assert_eq!(doc.value(id(&doc, "site")), Some(".com"));
    open(&mut doc, "find");
    assert_eq!(label(&doc, key(&doc, P1, "enter")), "Search", "a search field's own");

    // None: Enter submits, as on the host's keyboard, and a click opens nothing.
    let pad_field = id(&doc, "pad");
    step(&mut doc, |d| d.focus(P1, None, FocusFrom::Keyboard));
    assert_eq!(open(&mut doc, "pad"), KeyOutcome::Submitted(pad_field));
    assert!(!doc.keyboard_open(P1));
    let r = doc.element_rect(pad_field).unwrap();
    step(&mut doc, |d| d.focus_at(P1, r.x + 5.0, r.y + 5.0));
    assert!(!doc.keyboard_open(P1));
}

/// The Enter key says what `enterkeyhint` says and does it: Next and Previous move the focus as Tab does, and
/// the keyboard opens by the next field with the focus on its first key; Go submits; Enter in a text area types
/// a line break.
#[test]
fn the_enter_key_follows_enterkeyhint() {
    let mut doc = Document::from_html("fields.html", FIELDS);
    step(&mut doc, |_| ());
    doc.set_keyboard_mode(P1, KeyboardMode::OnScreen);
    let mail = id(&doc, "mail");
    step(&mut doc, |d| d.focus(P1, Some(mail), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(P1, Key::Enter, false));
    let next = key(&doc, P1, "enter");
    assert_eq!(
        (label(&doc, next), doc.attr(next, "data-enter")),
        ("Next".into(), Some("next"))
    );
    step(&mut doc, |d| d.focus(P1, Some(next), FocusFrom::Keyboard));
    let KeyOutcome::Focused(one) = step(&mut doc, |d| d.key_down(P1, Key::Enter, false)) else {
        panic!("Next didn't move the focus")
    };
    let pin = id(&doc, "pin");
    assert_eq!(doc.editing(P1), Some(pin));
    assert!(doc.keyboard_open(P1));
    assert_eq!((doc.focused(P1), doc.attr(one, "data-key")), (Some(one), Some("1")));
    // Go submits and closes.
    let go = key(&doc, P1, "enter");
    assert_eq!(step(&mut doc, |d| d.activate(P1, go)), KeyOutcome::Submitted(pin));
    assert!(!doc.keyboard_open(P1));
    assert_eq!(doc.focused(P1), Some(pin));
    // Previous, from the next field on.
    let amount = id(&doc, "amount");
    step(&mut doc, |d| d.focus(P1, Some(amount), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(P1, Key::Enter, false));
    let prev = key(&doc, P1, "enter");
    assert_eq!(label(&doc, prev), "Prev");
    step(&mut doc, |d| d.activate(P1, prev));
    assert_eq!(doc.editing(P1), Some(pin));
    // Enter in a text area types a line break, and the keyboard stays.
    let note = id(&doc, "note");
    step(&mut doc, |d| d.focus(P1, Some(note), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(P1, Key::Enter, false));
    let enter = key(&doc, P1, "enter");
    assert_eq!(label(&doc, enter), "Enter");
    assert_eq!(step(&mut doc, |d| d.activate(P1, enter)), KeyOutcome::Edited(note));
    assert_eq!(doc.value(note), Some("\n"));
    assert!(doc.keyboard_open(P1));
    // On the host's keyboard, Enter in a Next field moves on too.
    doc.set_keyboard_mode(P1, KeyboardMode::Host);
    step(&mut doc, |d| d.focus(P1, Some(mail), FocusFrom::Keyboard));
    assert_eq!(
        step(&mut doc, |d| d.key_down(P1, Key::Enter, false)),
        KeyOutcome::Focused(pin)
    );
}

/// Shift turns on by itself as `autocapitalize` says: at each word's start, at each sentence's, or locked.
#[test]
fn shift_follows_autocapitalize() {
    let mut doc = Document::from_html("fields.html", FIELDS);
    step(&mut doc, |_| ());
    doc.set_keyboard_mode(P1, KeyboardMode::OnScreen);
    let press = |doc: &mut Document, name: &str| {
        let k = key(doc, P1, name);
        step(doc, |d| d.activate(P1, k));
    };
    let shift = |doc: &Document| doc.fields.keyboards[0].as_ref().unwrap().shift;
    // Words.
    let name = id(&doc, "name");
    step(&mut doc, |d| d.focus(P1, Some(name), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(P1, Key::Enter, false));
    assert_eq!(shift(&doc), Shift::Once);
    assert_eq!(label(&doc, key(&doc, P1, "a")), "A");
    for k in ["a", "d", "a", "space", "l"] {
        press(&mut doc, k);
    }
    assert_eq!(doc.value(name), Some("Ada L"));
    // Sentences, in a text area.
    let note = id(&doc, "note");
    step(&mut doc, |d| d.focus(P1, Some(note), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(P1, Key::Enter, false));
    for k in ["h", "i", "space", "t", "h", "e", "r", "e", ".", "space", "o", "k"] {
        press(&mut doc, k);
    }
    assert_eq!(doc.value(note), Some("Hi there. Ok"));
    // Characters: locked, shown on the key.
    let find = id(&doc, "find");
    step(&mut doc, |d| d.focus(P1, Some(find), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(P1, Key::Enter, false));
    assert_eq!(shift(&doc), Shift::Locked);
    let shift_key = key(&doc, P1, "shift");
    assert!(has_class(&doc, shift_key, "locked"));
    for k in ["g", "g"] {
        press(&mut doc, k);
    }
    assert_eq!(doc.value(find), Some("GG"));
    // Default: Shift is the user's alone.
    let site = id(&doc, "site");
    step(&mut doc, |d| d.focus(P1, Some(site), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(P1, Key::Enter, false));
    assert_eq!(shift(&doc), Shift::Off, "unlocked for a field that doesn't say");
}

/// Hints changed while a keyboard is open relayout it at once, the focus moving from a key that went to the
/// new first key; a field that comes to want none closes it. Split-screen players each keep their own.
#[test]
fn keyboards_follow_hints_changed_while_open() {
    let mut doc = Document::from_html("fields.html", FIELDS);
    step(&mut doc, |_| ());
    let p2 = User::new(2).unwrap();
    for u in [P1, p2] {
        doc.set_keyboard_mode(u, KeyboardMode::OnScreen);
    }
    let (name, phone) = (id(&doc, "name"), id(&doc, "phone"));
    step(&mut doc, |d| d.focus(P1, Some(name), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(P1, Key::Enter, false));
    step(&mut doc, |d| d.focus(p2, Some(phone), FocusFrom::Keyboard));
    step(&mut doc, |d| d.key_down(p2, Key::Enter, false));
    assert_eq!(keyboard_attr(&doc, P1, "data-mode"), Some("text"));
    assert_eq!(keyboard_attr(&doc, p2, "data-mode"), Some("tel"));
    // Player one's focus is on a key that goes.
    let q = key(&doc, P1, "q");
    step(&mut doc, |d| d.focus(P1, Some(q), FocusFrom::Keyboard));
    step(&mut doc, |d| d.set_attr(name, "inputmode", Some("numeric")));
    assert_eq!(keyboard_attr(&doc, P1, "data-mode"), Some("numeric"));
    assert_eq!(doc.focused(P1), Some(key(&doc, P1, "1")));
    assert_eq!(doc.editing(P1), Some(name));
    assert_eq!(
        keyboard_attr(&doc, p2, "data-mode"),
        Some("tel"),
        "the other player's stays"
    );
    // The gamepad still moves among the new keys.
    step(&mut doc, |d| d.key_down(P1, Key::Right, false));
    assert_eq!(doc.focused(P1), Some(key(&doc, P1, "2")));
    step(&mut doc, |d| d.set_attr(name, "enterkeyhint", Some("send")));
    assert_eq!(label(&doc, key(&doc, P1, "enter")), "Send");
    step(&mut doc, |d| d.set_attr(name, "inputmode", Some("none")));
    assert!(!doc.keyboard_open(P1));
    assert_eq!(doc.focused(P1), Some(name));
    assert!(doc.keyboard_open(p2));
}
