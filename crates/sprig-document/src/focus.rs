//! Users and their input: each user (a player, a person at the screen) has a pointer that hovers and presses,
//! and a focus moved by Tab, the arrow keys or a d-pad, and they act on the page at once without taking each
//! other's state away. An element is `:hover` while any user's pointer is over it, and `:hover-by(2)` while
//! the second user's is; the same goes for `:active`, `:focus`, `:focus-visible` and `:focus-within`.

use sprig_dom::{ElementState, NodeId, NodeKind, USERS};
use sprig_layout::Rect;
use sprig_style::computed::{Display, Visibility};

use crate::Document;

/// One of the users a document tells apart, numbered from 1 up to 8. A page used by one person needs only
/// [`User::FIRST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct User(u8);

impl User {
    /// The first user, and the only one a page used by one person needs.
    pub const FIRST: User = User(1);

    /// User `n`, from 1 up to 8; `None` past those.
    pub fn new(n: u8) -> Option<User> {
        (1..=USERS).contains(&n).then_some(User(n))
    }

    /// The user's number, from 1: what `:hover-by(n)` and the others name.
    pub fn number(self) -> u8 {
        self.0
    }

    fn bit(self) -> u8 {
        1 << (self.0 - 1)
    }

    pub(crate) fn index(self) -> usize {
        usize::from(self.0 - 1)
    }
}

/// How the focus came to move, for `:focus-visible`: focus from the keyboard is shown, focus from the pointer
/// isn't, and a script's focus is shown unless the user's last focus was from the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusFrom {
    Keyboard,
    Pointer,
    Script,
}

/// A key that moves a user's focus or acts on what it's on: see [`Document::key_down`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Key {
    /// Moves the focus along the Tab order; with Shift, back.
    Tab,
    /// Activates the focused button or link.
    Enter,
    /// Presses the focused button; it's activated when Space is let go.
    Space,
    /// The arrow keys (or a d-pad) move the focus to the nearest focusable element that way. In a text field,
    /// Left and Right move the caret instead (with Shift, the selection's end).
    Up,
    Down,
    Left,
    Right,
    /// In a text field: deletes the selection, or the character before the caret (Backspace) or after it.
    Backspace,
    Delete,
    /// In a text field: moves the caret to the start or the end (with Shift, the selection's end).
    Home,
    End,
    /// Closes the user's on-screen keyboard.
    Escape,
    /// In a text field: selects the whole value (Ctrl+A, for a host to map).
    SelectAll,
    /// Scroll the nearest scroll container of the user's focus (or pointer) by most of its height.
    PageUp,
    PageDown,
    /// In a text field: moves the caret to the start of the word before it, or past the end of the word after it
    /// (with Shift, the selection's end): Ctrl+Left and Ctrl+Right, or Option on a Mac.
    WordLeft,
    WordRight,
    /// In a text field: deletes the selection, or else back to the start of the word before the caret
    /// (Ctrl+Backspace) or on past the end of the word after it (Ctrl+Delete).
    BackspaceWord,
    DeleteWord,
    /// In a text field: copies the selection, for the host to put on its clipboard ([`KeyOutcome::Copied`]).
    Copy,
    /// In a text field: copies the selection and deletes it ([`KeyOutcome::Cut`]).
    Cut,
    /// In a text field: asks the host for its clipboard's text ([`KeyOutcome::Paste`]), which it types in.
    Paste,
}

/// What a key did: see [`Document::key_down`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyOutcome {
    /// Nothing: the key is the host's (an arrow key with nothing focused, or nothing that way, can scroll the
    /// page).
    Ignored,
    /// The user's focus moved to this element, and its scroll containers scrolled to show it. A host that
    /// scrolls the page itself shows [`Document::element_rect`] too.
    Focused(NodeId),
    /// Taken, with nothing more to do yet: Space pressing a button, Ctrl+A selecting the page's text.
    Pressed,
    /// This button or link was activated, as a click would: what that does is the host's to do.
    Activated(NodeId),
    /// The value of this text field or slider changed, or this checkbox or radio button was checked or
    /// unchecked: [`Document::value`] and [`Document::checked`] have it.
    Edited(NodeId),
    /// The user's caret or selection in this text field moved, or the key was taken with nothing to do (Backspace
    /// at the start).
    Caret(NodeId),
    /// Enter in this text field, for a user typing on the host's keyboard: what submitting does is the host's to
    /// do.
    Submitted(NodeId),
    /// The user copied their selection in this text field, or on the page from text that flows in this element:
    /// [`Document::copied`] has the text, for the host to put on its clipboard.
    Copied(NodeId),
    /// The user cut their selection from this text field: copied, as [`KeyOutcome::Copied`], and deleted.
    Cut(NodeId),
    /// The user asked to paste into this text field: the host sends its clipboard's text as
    /// [`crate::Input::Text`] (a browser does as its paste event comes in).
    Paste(NodeId),
    /// A key scrolled this scroll container: an arrow key with nowhere to move the focus, Page Up or Down, Home
    /// or End, or Space off a button.
    Scrolled(NodeId),
    /// A drag was dropped on this drop target: [`Document::dropped`] has what it carried.
    Dropped(NodeId),
}

/// One user's input state.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct UserInput {
    /// The element under the user's pointer.
    hovered: Option<NodeId>,
    /// The element the user's pointer is pressing.
    pressed: Option<NodeId>,
    /// The user's focused element.
    focused: Option<NodeId>,
    /// Whether the user's last focus from the keyboard or the pointer was from the pointer, so a script's focus
    /// isn't shown (`:focus-visible`).
    pointer_focus: bool,
    /// The button Space pressed, to activate when it's let go.
    space_pressed: Option<NodeId>,
    /// Where the user's pointer is on the page, while it's on it (see [`Document::input`]).
    pub(crate) pointer: Option<(f32, f32)>,
    /// What the user's primary button went down on, while it's down: a click when it comes up there too.
    pub(crate) press_target: Option<NodeId>,
    pub(crate) button_down: bool,
}

/// Every user's input state.
pub(crate) type Users = [UserInput; USERS as usize];

/// The tags that are focusable without a `tabindex`.
#[derive(Clone, Copy)]
struct Tags {
    a: Option<sprig_dom::Atom>,
    button: Option<sprig_dom::Atom>,
    input: Option<sprig_dom::Atom>,
    textarea: Option<sprig_dom::Atom>,
    select: Option<sprig_dom::Atom>,
    href: Option<sprig_dom::Atom>,
    tabindex: Option<sprig_dom::Atom>,
    disabled: Option<sprig_dom::Atom>,
    /// Elements whose children aren't rendered as boxes: fallback content, or an svg's drawing.
    replaced: [Option<sprig_dom::Atom>; 3],
}

/// Where an element is in the Tab order: positive `tabindex`es first, in their order, then the rest as they
/// come in the document.
type TabKey = (bool, i32, usize);

impl Document {
    fn tags(&self) -> Tags {
        let a = &self.atoms;
        Tags {
            a: a.get("a"),
            button: a.get("button"),
            input: a.get("input"),
            textarea: a.get("textarea"),
            select: a.get("select"),
            href: a.get("href"),
            tabindex: a.get("tabindex"),
            disabled: a.get("disabled"),
            replaced: [a.get("canvas"), a.svg(), a.get("lottie")],
        }
    }

    /// Turns `state` on or off for one user on one element. The element's own state is on while any user's
    /// is; it's restyled when either changes.
    fn set_user_state(&mut self, node: NodeId, user: User, state: ElementState, on: bool) {
        let Some(n) = self.tree.get_mut(node) else { return };
        if !matches!(n.kind, NodeKind::Element(_)) {
            return;
        }
        let before = n.users.get(state);
        n.users.set(state, user.bit(), on);
        let after = n.users.get(state);
        if before == after {
            return;
        }
        n.state.set(state, after != 0);
        self.restyle_from(node, &[sprig_style::Feature::State]);
    }

    /// Turns `state` on or off for one user on element `node` and its ancestors.
    fn set_user_chain(&mut self, node: Option<NodeId>, user: User, state: ElementState, on: bool) {
        let mut next = node;
        while let Some(n) = next {
            next = self.tree.get(n).and_then(|x| x.parent());
            self.set_user_state(n, user, state, on);
        }
    }

    /// Moves one user's `state` from one element and its ancestors to another and its (either can be `None`):
    /// what's on both chains keeps it.
    fn move_user_chain(&mut self, user: User, from: Option<NodeId>, to: Option<NodeId>, state: ElementState) {
        // The chains are walked, not collected: they're only as long as the tree is deep.
        let on_chain = |tree: &sprig_dom::Tree, top: Option<NodeId>, n: NodeId| {
            top.is_some_and(|t| t == n || tree.get(t).is_some() && tree.ancestors(t).any(|a| a == n))
        };
        let mut next = from;
        while let Some(n) = next {
            next = self.tree.get(n).and_then(|x| x.parent());
            if !on_chain(&self.tree, to, n) {
                self.set_user_state(n, user, state, false);
            }
        }
        self.set_user_chain(to, user, state, true);
    }

    /// Moves `user`'s pointer onto element `to` (`None`: off every element). It and its ancestors are hovered
    /// by the user (`:hover-by(n)`), and `:hover` while any user hovers them, so an element stays hovered until
    /// every pointer over it has left.
    pub fn set_hovered(&mut self, user: User, to: Option<NodeId>) {
        let from = std::mem::replace(&mut self.users[user.index()].hovered, to);
        self.move_user_chain(user, from, to, ElementState::HOVER);
    }

    /// The element under `user`'s pointer, as [`Document::set_hovered`] left it.
    pub fn hovered(&self, user: User) -> Option<NodeId> {
        self.users[user.index()].hovered
    }

    /// Presses `user`'s pointer on element `on` (`None`: lets it go). It and its ancestors are active for the
    /// user (`:active-by(n)`), and `:active` while any user presses them.
    pub fn set_pressed(&mut self, user: User, on: Option<NodeId>) {
        let from = std::mem::replace(&mut self.users[user.index()].pressed, on);
        self.move_user_chain(user, from, on, ElementState::ACTIVE);
        // Still active while Space presses it.
        let space = self.users[user.index()].space_pressed;
        self.set_user_chain(space, user, ElementState::ACTIVE, true);
    }

    /// An element's tab index: its `tabindex`, or 0 for a button, a link with an `href` and a text field, or
    /// `None` when it can't be focused at all (it's disabled, or nothing makes it focusable). A negative one can
    /// be focused by the pointer or a script, but isn't in the Tab order.
    fn tab_index(&self, node: NodeId, t: &Tags) -> Option<i32> {
        let e = self.tree.element(node)?;
        let attr = |name: Option<sprig_dom::Atom>| name.and_then(|n| e.attr(n));
        if attr(t.disabled).is_some() {
            return None;
        }
        if let Some(i) = attr(t.tabindex) {
            // As HTML parses it: an integer, with what follows ignored; anything else is as if it weren't there.
            let v = i.value.trim_start();
            let digits = v.strip_prefix(['-', '+']).unwrap_or(v);
            let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
            if end > 0 {
                let n: i32 = digits[..end].parse().unwrap_or(i32::MAX);
                return Some(if v.starts_with('-') { -n } else { n });
            }
        }
        let tag = Some(e.tag);
        let native = tag == t.button
            || tag == t.input
            || tag == t.textarea
            || tag == t.select
            || (tag == t.a && attr(t.href).is_some());
        native.then_some(0)
    }

    /// Whether an element is rendered and visible in the live frame (when there is one), so it can take the
    /// focus.
    fn shown(&self, node: NodeId, t: &Tags) -> bool {
        let Some((frame, _)) = self.current.as_ref() else {
            return true;
        };
        frame
            .styles
            .get(node)
            .is_some_and(|s| s.visibility == Visibility::Visible && s.display != Display::None)
            && !self
                .tree
                .ancestors(node)
                .any(|a| self.tree.element(a).is_some_and(|e| t.replaced.contains(&Some(e.tag))))
    }

    /// Whether element `node` can take the focus: a button, a link with an `href`, a text field or anything with
    /// a `tabindex`, that isn't disabled and is rendered and visible in the live frame.
    pub fn is_focusable(&self, node: NodeId) -> bool {
        let t = self.tags();
        self.tab_index(node, &t).is_some() && self.shown(node, &t)
    }

    /// Whether `node` has what it takes to be focused, whether or not it's rendered (there may be no frame yet).
    pub(crate) fn takes_focus(&self, node: NodeId) -> bool {
        self.tab_index(node, &self.tags()).is_some()
    }

    /// Whether `user`'s focus was last moved by a pointer, so focus moved by a script isn't shown.
    pub(crate) fn pointer_focus(&self, user: User) -> bool {
        self.users[user.index()].pointer_focus
    }

    pub(crate) fn set_pointer_focus(&mut self, user: User, on: bool) {
        self.users[user.index()].pointer_focus = on;
    }

    /// `user`'s focused element, if any.
    pub fn focused(&self, user: User) -> Option<NodeId> {
        self.users[user.index()].focused
    }

    /// Moves `user`'s focus to element `node`, or takes it away with `None`. Users focus elements apart, and
    /// two can focus the same one. The element matches `:focus` and `:focus-by(n)` (and `:focus-visible` and
    /// `:focus-visible-by(n)` when `from` says it's to be shown), and it and its ancestors match `:focus-within`
    /// and `:focus-within-by(n)`. Returns whether anything changed; an element that can't be focused (see
    /// [`Document::is_focusable`]) leaves the focus where it was.
    pub fn focus(&mut self, user: User, node: Option<NodeId>, from: FocusFrom) -> bool {
        if node.is_some_and(|n| !self.is_focusable(n) || !self.may_focus(user, n)) {
            return false;
        }
        self.move_focus(user, node, from)
    }

    /// [`Document::focus`], to an element known to be focusable (or about to be: an on-screen key whose
    /// keyboard just opened).
    pub(crate) fn move_focus(&mut self, user: User, node: Option<NodeId>, from: FocusFrom) -> bool {
        let u = &mut self.users[user.index()];
        let visible = match from {
            FocusFrom::Keyboard => true,
            FocusFrom::Pointer => false,
            FocusFrom::Script => !u.pointer_focus,
        };
        if from != FocusFrom::Script {
            u.pointer_focus = !visible;
        }
        let old = u.focused;
        let was_visible = old.is_some_and(|n| {
            self.tree
                .get(n)
                .is_some_and(|x| x.users.get(ElementState::FOCUS_VISIBLE) & user.bit() != 0)
        });
        if old == node && (node.is_none() || was_visible == visible) {
            return false;
        }
        // A button pressed with Space that loses the focus isn't activated.
        self.release_space(user);
        if let Some(o) = old {
            self.set_user_state(o, user, ElementState::FOCUS, false);
            self.set_user_state(o, user, ElementState::FOCUS_VISIBLE, false);
        }
        self.move_user_chain(user, old, node, ElementState::FOCUS_WITHIN);
        if let Some(n) = node {
            self.set_user_state(n, user, ElementState::FOCUS, true);
            self.set_user_state(n, user, ElementState::FOCUS_VISIBLE, visible);
        }
        self.users[user.index()].focused = node;
        self.focus_moved(user, node);
        true
    }

    /// Lets go of the button Space pressed for `user`, if any, without activating it.
    pub(crate) fn release_space(&mut self, user: User) {
        if let Some(p) = self.users[user.index()].space_pressed.take() {
            let pressed = self.users[user.index()].pressed;
            self.set_user_chain(Some(p), user, ElementState::ACTIVE, false);
            self.set_user_chain(pressed, user, ElementState::ACTIVE, true);
        }
    }

    /// Takes every user's pointer, press and focus off `node` and what's under it, before they're removed from
    /// the tree: the elements above them stop matching `:hover`, `:active` and `:focus-within` for those users.
    pub(crate) fn release_inside(&mut self, node: NodeId) {
        let inside = |tree: &sprig_dom::Tree, n: Option<NodeId>| n.is_some_and(|n| tree.is_inside(n, node));
        for i in 1..=USERS {
            let user = User(i);
            let u = self.users[user.index()];
            if inside(&self.tree, u.pressed) || inside(&self.tree, u.space_pressed) {
                // Both presses' chains off, then what's left of them on again.
                self.set_user_chain(u.pressed, user, ElementState::ACTIVE, false);
                self.set_user_chain(u.space_pressed, user, ElementState::ACTIVE, false);
                let keep = |tree: &sprig_dom::Tree, n: Option<NodeId>| n.filter(|&n| !tree.is_inside(n, node));
                let (pressed, space) = (keep(&self.tree, u.pressed), keep(&self.tree, u.space_pressed));
                self.users[user.index()].pressed = pressed;
                self.users[user.index()].space_pressed = space;
                self.set_user_chain(pressed, user, ElementState::ACTIVE, true);
                self.set_user_chain(space, user, ElementState::ACTIVE, true);
            }
            if inside(&self.tree, u.hovered) {
                self.set_hovered(user, None);
            }
            if inside(&self.tree, u.focused) {
                self.move_focus(user, None, FocusFrom::Script);
            }
        }
    }

    /// Turns off (`on` false, before `node` is moved) or on again (after) the states users hold on `node`'s
    /// ancestors from inside it: `:hover`, `:active` and `:focus-within`. What's inside keeps its own.
    pub(crate) fn chain_above(&mut self, node: NodeId, on: bool) {
        let parent = self.tree.get(node).and_then(|n| n.parent());
        for i in 1..=USERS {
            let user = User(i);
            let u = self.users[user.index()];
            let held = [
                (u.hovered, ElementState::HOVER),
                (u.pressed, ElementState::ACTIVE),
                (u.space_pressed, ElementState::ACTIVE),
                (u.focused, ElementState::FOCUS_WITHIN),
            ];
            let inside = |tree: &sprig_dom::Tree, n: Option<NodeId>| n.is_some_and(|n| tree.is_inside(n, node));
            for (n, state) in held {
                if inside(&self.tree, n) {
                    self.set_user_chain(parent, user, state, on);
                }
            }
            // What turning a chain off took from a state held from outside, put back.
            if !on {
                for (n, state) in held {
                    if !inside(&self.tree, n) {
                        self.set_user_chain(n, user, state, true);
                    }
                }
            }
        }
    }

    /// Takes the focus away from every user whose focused element can no longer have it.
    pub(crate) fn check_focus(&mut self, node: NodeId) {
        for i in 1..=USERS {
            let user = User(i);
            if self.focused(user) == Some(node) && !self.is_focusable(node) {
                self.focus(user, None, FocusFrom::Script);
            }
        }
    }

    /// Moves `user`'s focus along the Tab order from their focused element, or from the start (the end, `back`)
    /// when nothing is: elements with a positive `tabindex` first, lowest first, then those with 0 and the
    /// buttons, links and text fields, in document order, skipping what's disabled or not rendered. It wraps
    /// around. The focus is shown, and the element scrolled into view. Returns the focused element.
    pub fn focus_next(&mut self, user: User, back: bool) -> Option<NodeId> {
        let t = self.tags();
        let root = self.tree.root();
        // From where the focused element is in the order; one out of it (tabindex -1) is where it is in the
        // document.
        let from: Option<TabKey> = self.focused(user).and_then(|f| {
            let at = self.tree.descendants(root).position(|n| n == f)?;
            let i = self.tab_index(f, &t).unwrap_or(0);
            Some(if i > 0 { (false, i, at) } else { (true, 0, at) })
        });
        let mut next: Option<(TabKey, NodeId)> = None;
        let mut wrap: Option<(TabKey, NodeId)> = None;
        for (at, n) in self.tree.descendants(root).enumerate() {
            if !matches!(self.tree.node(n).kind, NodeKind::Element(_)) {
                continue;
            }
            let Some(i) = self.tab_index(n, &t).filter(|&i| i >= 0) else {
                continue;
            };
            let key = if i > 0 { (false, i, at) } else { (true, 0, at) };
            if from.is_some_and(|f| f == key) || !self.shown(n, &t) || !self.reachable(user, n) {
                continue;
            }
            let ahead = from.is_none_or(|f| if back { key < f } else { key > f });
            let better =
                |best: &Option<(TabKey, NodeId)>| best.is_none_or(|(b, _)| if back { key > b } else { key < b });
            if ahead && from.is_some() {
                if better(&next) {
                    next = Some((key, n));
                }
            } else if better(&wrap) {
                wrap = Some((key, n));
            }
        }
        let (_, n) = next.or(wrap)?;
        self.focus(user, Some(n), FocusFrom::Keyboard);
        self.scroll_into_view(n);
        Some(n)
    }

    /// Moves `user`'s focus from their focused element to the nearest one in the Tab order that lies `toward`
    /// it, as the arrow keys or a gamepad's d-pad do: the nearest in that direction, counting distance across it
    /// twice so what's in line comes first. Returns the focused element, or `None` when nothing is focused or
    /// nothing lies that way. The focus is shown, and the element scrolled into view.
    pub fn focus_toward(&mut self, user: User, toward: Key) -> Option<NodeId> {
        let from = self.focused(user)?;
        let at = self.element_rect(from)?;
        let t = self.tags();
        let center = |r: &Rect| (r.x + 0.5 * r.w, r.y + 0.5 * r.h);
        let (cx, cy) = center(&at);
        let mut best: Option<((f32, f32), NodeId)> = None;
        for n in self.tree.descendants(self.tree.root()) {
            if n == from
                || !matches!(self.tree.node(n).kind, NodeKind::Element(_))
                || self.tab_index(n, &t).is_none_or(|i| i < 0)
                || !self.shown(n, &t)
                || !self.reachable(user, n)
            {
                continue;
            }
            let Some(r) = self.element_rect(n) else { continue };
            let (x, y) = center(&r);
            // How far it is that way (from edge to edge, 0 when they overlap), and how far off to the side.
            let gap = |a0: f32, a1: f32, b0: f32, b1: f32| (b0 - a1).max(a0 - b1).max(0.0);
            let (ahead, along, across) = match toward {
                Key::Down => (
                    y > cy,
                    (r.y - at.bottom()).max(0.0),
                    gap(at.x, at.right(), r.x, r.right()),
                ),
                Key::Up => (
                    y < cy,
                    (at.y - r.bottom()).max(0.0),
                    gap(at.x, at.right(), r.x, r.right()),
                ),
                Key::Right => (
                    x > cx,
                    (r.x - at.right()).max(0.0),
                    gap(at.y, at.bottom(), r.y, r.bottom()),
                ),
                Key::Left => (
                    x < cx,
                    (at.x - r.right()).max(0.0),
                    gap(at.y, at.bottom(), r.y, r.bottom()),
                ),
                _ => return None,
            };
            if !ahead {
                continue;
            }
            // Ties go to the one whose center is nearest.
            let score = (along + 2.0 * across, (x - cx).abs() + (y - cy).abs());
            if best.is_none_or(|(b, _)| score < b) {
                best = Some((score, n));
            }
        }
        let (_, n) = best?;
        self.focus(user, Some(n), FocusFrom::Keyboard);
        self.scroll_into_view(n);
        Some(n)
    }

    /// Focuses what a press of `user`'s pointer at a point of the live frame focuses: the nearest element that
    /// can take the focus, from the element there up; or takes the user's focus away when there's none. The
    /// focus isn't shown (no `:focus-visible`). In a text field, it puts the user's caret by the point, and opens
    /// their on-screen keyboard if they type on it. Returns the focused element.
    pub fn focus_at(&mut self, user: User, x: f32, y: f32) -> Option<NodeId> {
        let mut at = self.hit_test(x, y);
        while let Some(n) = at {
            if self.is_focusable(n) && self.may_focus(user, n) {
                break;
            }
            at = self.tree.node(n).parent();
        }
        self.focus(user, at, FocusFrom::Pointer);
        if let Some(n) = at.filter(|&n| self.focused(user) == Some(n) && self.is_text_field(n)) {
            self.pointer_in_field(user, n, x, y);
        }
        self.focused(user)
    }

    /// Where element `node` is drawn in the live frame, in page pixels: its border box, or for an inline
    /// element, what its text covers. Scroll containers it's in move it; transforms don't (see
    /// [`Document::drawn_rect`]). `None` when it isn't rendered or there's no frame yet.
    pub fn element_rect(&self, node: NodeId) -> Option<Rect> {
        let mut rect = self.laid_out_rect(node)?;
        for a in self.tree.ancestors(node) {
            let (sx, sy) = self.media.scroll_offset(a);
            rect.x -= sx;
            rect.y -= sy;
        }
        Some(rect)
    }

    /// Where element `node` is drawn in the live frame, in page pixels, moved by the scroll containers it's in
    /// and by the transforms it's drawn through, its own and its ancestors' (a host's translates, running
    /// transitions): the box around its corners. A window placed with a translate has its fields here.
    pub fn drawn_rect(&self, node: NodeId) -> Option<Rect> {
        let rect = self.laid_out_rect(node)?;
        let (frame, _) = self.current.as_ref()?;
        let viewport = (frame.viewport.width, frame.viewport.height);
        let mut corners = [
            [rect.x, rect.y],
            [rect.right(), rect.y],
            [rect.x, rect.bottom()],
            [rect.right(), rect.bottom()],
        ];
        // From the element out, as hit testing goes in: each box's transform maps its own coordinates to its
        // parent's content, which its parent's scroll moves.
        for a in std::iter::once(node).chain(self.tree.ancestors(node)) {
            if a != node {
                let (sx, sy) = self.media.scroll_offset(a);
                for c in &mut corners {
                    c[0] -= sx;
                    c[1] -= sy;
                }
            }
            let (Some(b), Some(style)) = (frame.layout.box_of(a), frame.styles.get(a)) else {
                continue;
            };
            let ctx = style.length_ctx(frame.styles.root, viewport);
            if let Some(t) = sprig_paint::transform_now(style, b.rect, &ctx, &self.media, a) {
                for c in &mut corners {
                    *c = sprig_paint::vector::apply(&t, *c);
                }
            }
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for [x, y] in corners {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Where page point (`x`, `y`) is in the coordinates [`Document::element_rect`] has `node` in: the point
    /// taken back through the transforms `node` is drawn through, its ancestors' and its own, as hit testing
    /// takes it. A click on a field in a moved, scaled or turned window lands on the character under it.
    /// `None` when there's no frame, or a transform flattens the point away.
    pub(crate) fn to_layout(&self, node: NodeId, x: f32, y: f32) -> Option<(f32, f32)> {
        let (frame, _) = self.current.as_ref()?;
        let viewport = (frame.viewport.width, frame.viewport.height);
        let chain: Vec<NodeId> = std::iter::once(node).chain(self.tree.ancestors(node)).collect();
        let mut p = [x, y];
        // From the outside in, undoing what drawn_rect does from the inside out.
        for &a in chain.iter().rev() {
            if let (Some(b), Some(style)) = (frame.layout.box_of(a), frame.styles.get(a)) {
                let ctx = style.length_ctx(frame.styles.root, viewport);
                if let Some(t) = sprig_paint::transform_now(style, b.rect, &ctx, &self.media, a) {
                    p = sprig_paint::vector::apply(&sprig_paint::vector::invert(&t)?, p);
                }
            }
            if a != node {
                let (sx, sy) = self.media.scroll_offset(a);
                p[0] += sx;
                p[1] += sy;
            }
        }
        // Back in element_rect's coordinates, which take the scrolls off.
        for &a in &chain[1..] {
            let (sx, sy) = self.media.scroll_offset(a);
            p[0] -= sx;
            p[1] -= sy;
        }
        Some((p[0], p[1]))
    }

    /// Element `node`'s box (or its text's) as laid out, before scrolling and transforms.
    fn laid_out_rect(&self, node: NodeId) -> Option<Rect> {
        let (frame, _) = self.current.as_ref()?;
        let rect = match frame.layout.box_of(node) {
            Some(b) => b.rect,
            None => {
                let (mut x0, mut y0) = (f32::INFINITY, f32::INFINITY);
                let (mut x1, mut y1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
                for t in &frame.layout.texts {
                    let p = &t.paragraph;
                    for span in t.content.spans.iter().filter(|s| s.node == node) {
                        for line in &p.lines {
                            let shift = t.shift(line);
                            for g in &p.glyphs[line.glyphs.clone()] {
                                if span.range.contains(&(g.cluster as usize)) {
                                    x0 = x0.min(t.rect.x + g.x + shift);
                                    x1 = x1.max(t.rect.x + g.x + shift + g.advance);
                                    y0 = y0.min(t.rect.y + line.top);
                                    y1 = y1.max(t.rect.y + line.top + line.height);
                                }
                            }
                        }
                    }
                }
                if x0 > x1 {
                    return None;
                }
                Rect::new(x0, y0, x1 - x0, y1 - y0)
            }
        };
        Some(rect)
    }

    /// Scrolls the scroll containers element `node` is in, innermost first, as little as shows it in each (its
    /// start, if it doesn't fit). Returns where it is then, as [`Document::element_rect`] has it, for a host
    /// that scrolls the page to show it too.
    pub fn scroll_into_view(&mut self, node: NodeId) -> Option<Rect> {
        let mut rect = self.element_rect(node)?;
        let mut next = self.tree.node(node).parent();
        while let Some(a) = next {
            next = self.tree.node(a).parent();
            if self.kept_scroll_range(a).is_none() {
                continue;
            }
            let Some(mut view) = self
                .current
                .as_ref()
                .and_then(|(f, _)| f.layout.box_of(a))
                .map(|b| b.padding_box())
            else {
                continue;
            };
            for o in self.tree.ancestors(a) {
                let (sx, sy) = self.media.scroll_offset(o);
                view.x -= sx;
                view.y -= sy;
            }
            // As little as shows it: its start when it's bigger than the view.
            let by = |r0: f32, r1: f32, v0: f32, v1: f32| {
                if r0 < v0 {
                    r0 - v0
                } else if r1 > v1 {
                    (r1 - v1).min(r0 - v0)
                } else {
                    0.0
                }
            };
            let dx = by(rect.x, rect.right(), view.x, view.right());
            let dy = by(rect.y, rect.bottom(), view.y, view.bottom());
            if (dx != 0.0 || dy != 0.0) && self.scroll_by(a, (dx, dy)) {
                rect = self.element_rect(node)?;
            }
        }
        Some(rect)
    }

    /// Handles a key of `user`'s going down: Tab moves their focus along the Tab order (back with `shift`), the
    /// arrow keys move it by direction (when something's focused), Enter activates their focused button or
    /// link, and Space presses their focused button (`:active`) to activate it when it's let go (see
    /// [`Document::key_up`]). Each user's keys act on their own focus alone.
    ///
    /// In a text field, the arrow keys, Home and End move the user's caret, Backspace and Delete delete, and
    /// Enter submits ([`KeyOutcome::Submitted`]) or opens their on-screen keyboard (see
    /// [`Document::set_keyboard_mode`]); typed text comes in through [`Document::insert_text`]. On their open
    /// on-screen keyboard, Enter or Space presses the focused key, and Escape closes it.
    ///
    /// Space presses a checkbox or radio button as it does a button, toggling it when let go. A slider's arrow
    /// keys, Page Up and Down, Home and End move it, and a radio button's arrow keys move the check (and the
    /// focus) through its group: [`KeyOutcome::Edited`].
    pub fn key_down(&mut self, user: User, key: Key, shift: bool) -> KeyOutcome {
        if let Some(out) = self.field_key(user, key, shift) {
            return out;
        }
        // A select's keys choose its options, or work its open list (a list box's Ctrl+A picks them all).
        if let Some(n) = self.focused(user)
            && let Some(out) = self.select_key(user, n, key, shift)
        {
            return out;
        }
        // Outside a field, the text selected on the page is copied, and all of it selected.
        match key {
            Key::Copy => {
                if let Some(owner) = self.copy_page_selection(user) {
                    return KeyOutcome::Copied(owner);
                }
            }
            Key::SelectAll if self.select_page(user) => return KeyOutcome::Pressed,
            _ => {}
        }
        let t = self.tags();
        let focused = self.focused(user);
        let focused_tag = focused.and_then(|n| self.tree.element(n)).map(|e| Some(e.tag));
        // A slider's keys move it; a radio button's arrows move the check, and the focus with it.
        if let Some(n) = focused
            && let Some(out) = self.control_key(n, key)
        {
            if let KeyOutcome::Edited(to) = out
                && to != n
            {
                self.focus(user, Some(to), FocusFrom::Keyboard);
            }
            return out;
        }
        // Inside `navkeys="app"`, these are the app's, as `EventKind::Key`s.
        if matches!(key, Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End)
            && focused.is_some_and(|n| self.app_keys(n))
        {
            return KeyOutcome::Pressed;
        }
        match key {
            Key::Tab => self
                .focus_next(user, shift)
                .map_or(KeyOutcome::Ignored, KeyOutcome::Focused),
            Key::Up | Key::Down | Key::Left | Key::Right => match self.focus_toward(user, key) {
                Some(n) => KeyOutcome::Focused(n),
                None => self.scroll_key(user, key, shift),
            },
            Key::Enter => match focused {
                Some(n) if focused_tag == Some(t.button) || focused_tag == Some(t.a) => KeyOutcome::Activated(n),
                _ => KeyOutcome::Ignored,
            },
            Key::Space => match focused {
                Some(n) if focused_tag == Some(t.button) || self.is_check(n) => {
                    let u = &mut self.users[user.index()];
                    if u.space_pressed != Some(n) {
                        u.space_pressed = Some(n);
                        self.set_user_chain(Some(n), user, ElementState::ACTIVE, true);
                    }
                    KeyOutcome::Pressed
                }
                // Space in a text field types.
                Some(n) if self.is_text_field(n) => KeyOutcome::Ignored,
                _ => self.scroll_key(user, key, shift),
            },
            Key::PageUp | Key::PageDown | Key::Home | Key::End => self.scroll_key(user, key, shift),
            Key::Backspace
            | Key::Delete
            | Key::Escape
            | Key::SelectAll
            | Key::WordLeft
            | Key::WordRight
            | Key::BackspaceWord
            | Key::DeleteWord
            | Key::Copy
            | Key::Cut
            | Key::Paste => KeyOutcome::Ignored,
        }
    }

    /// Whether `node` is in an element with `navkeys="app"`, which keeps the arrow keys, Home and End for the app.
    fn app_keys(&self, node: NodeId) -> bool {
        let Some(name) = self.atoms.get("navkeys") else {
            return false;
        };
        let mut at = Some(node);
        while let Some(n) = at {
            if let Some(a) = self.tree.element(n).and_then(|e| e.attr(name)) {
                return &*a.value == "app";
            }
            at = self.tree.node(n).parent();
        }
        false
    }

    /// Scrolls the nearest scroll container of `user`'s focus (or else of their pointer) that can move as `key`
    /// asks: an arrow key by 40 pixels, Page Up and Down (and Space, back with `shift`) by most of its height,
    /// Home and End to its start and end. [`KeyOutcome::Ignored`] when none can, for the host to scroll the page.
    fn scroll_key(&mut self, user: User, key: Key, shift: bool) -> KeyOutcome {
        const STEP: f32 = 40.0;
        let Some(from) = self.focused(user).or(self.hovered(user)) else {
            return KeyOutcome::Ignored;
        };
        let mut at = Some(from);
        while let Some(n) = at {
            at = self.tree.node(n).parent();
            let Some((w, h)) = self.kept_scroll_range(n) else {
                continue;
            };
            let Some(view) = self
                .current
                .as_ref()
                .and_then(|(f, _)| f.layout.box_of(n))
                .map(|b| b.padding_box())
            else {
                continue;
            };
            let (sx, sy) = self.media.scroll_offset(n);
            let page = 0.875 * view.h;
            let delta = match key {
                Key::Up => (0.0, -STEP),
                Key::Down => (0.0, STEP),
                Key::Left => (-STEP, 0.0),
                Key::Right => (STEP, 0.0),
                Key::PageUp => (0.0, -page),
                Key::Space if shift => (0.0, -page),
                Key::PageDown | Key::Space => (0.0, page),
                Key::Home => (-sx, -sy),
                Key::End => (w - sx, h - sy),
                _ => return KeyOutcome::Ignored,
            };
            let moves = |d: f32, s: f32, range: f32| (d < 0.0 && s > 0.0) || (d > 0.0 && s < range);
            if (moves(delta.0, sx, w) || moves(delta.1, sy, h)) && self.scroll_by(n, delta) {
                return KeyOutcome::Scrolled(n);
            }
        }
        KeyOutcome::Ignored
    }

    /// Handles a key of `user`'s coming up: Space activates the button it pressed, if that's still focused.
    pub fn key_up(&mut self, user: User, key: Key) -> KeyOutcome {
        if key != Key::Space {
            return KeyOutcome::Ignored;
        }
        let Some(n) = self.users[user.index()].space_pressed.take() else {
            return KeyOutcome::Ignored;
        };
        // Still active while the user's pointer presses it.
        let pressed = self.users[user.index()].pressed;
        self.set_user_chain(Some(n), user, ElementState::ACTIVE, false);
        self.set_user_chain(pressed, user, ElementState::ACTIVE, true);
        if self.focused(user) == Some(n) {
            // A checkbox or radio button toggles, as a click does.
            self.activate_control(n).unwrap_or(KeyOutcome::Activated(n))
        } else {
            KeyOutcome::Ignored
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Damage, Viewport};

    const U: User = User::FIRST;

    fn viewport() -> Viewport {
        Viewport {
            width: 400.0,
            height: 300.0,
            auto_height: false,
        }
    }

    /// Makes a change, brings the frame up to date and checks it against a fresh one.
    fn step<T>(doc: &mut Document, change: impl FnOnce(&mut Document) -> T) -> T {
        let out = change(doc);
        let damage = doc.update(viewport());
        let live = doc.current().unwrap().display_list.clone();
        let fresh = doc.frame(viewport()).display_list;
        assert_eq!(live, fresh, "after {damage:?}");
        out
    }

    fn id(doc: &Document, id: &str) -> NodeId {
        doc.element_by_id(id).unwrap()
    }

    fn has(doc: &Document, node: NodeId, state: ElementState) -> bool {
        doc.tree().node(node).state.contains(state)
    }

    const TAB: &str = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        button { display: block; width: 80px; height: 30px; padding: 0; border: 0 }
        .group:focus-within { background: #eef }
        :focus { color: red }
        button:focus-visible { outline: 3px solid blue }
        #list { height: 60px; overflow: auto }
    </style></head><body>
        <div class="group" id="top"><button id="a">A</button><button id="b">B</button><button id="c" disabled>C</button></div>
        <div><button id="d">D</button><span id="s" tabindex="-1">span</span><p id="e" tabindex="0">E</p></div>
        <p>Read <a id="l" href="x">a link</a> and <a id="n">not one</a>.</p>
        <div id="list"><button id="b1">1</button><button id="b2">2</button><button id="b3">3</button></div>
        <button id="first" tabindex="2">first</button>
        <button style="display: none">none</button><button style="visibility: hidden">hidden</button>
        <canvas><button id="fallback">f</button></canvas>
    </body></html>"#;

    /// Tab goes through positive tabindexes first, then the rest in document order, skipping what's disabled,
    /// not rendered or out of the order, and wraps; Shift+Tab goes back. Each step matches a fresh frame.
    #[test]
    fn tab_order() {
        let mut doc = Document::from_html("tab.html", TAB);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let order = ["first", "a", "b", "d", "e", "l", "b1", "b2", "b3", "first"];
        for want in order {
            let got = step(&mut doc, |d| d.key_down(U, Key::Tab, false));
            assert_eq!(got, KeyOutcome::Focused(id(&doc, want)), "{want}");
            assert!(has(&doc, id(&doc, want), ElementState::FOCUS_VISIBLE));
        }
        for want in ["b3", "b2"] {
            let got = step(&mut doc, |d| d.key_down(U, Key::Tab, true));
            assert_eq!(got, KeyOutcome::Focused(id(&doc, want)), "back to {want}");
        }
        // The list scrolled to show the third button, and the second shows without scrolling back.
        let list = id(&doc, "list");
        assert_eq!(doc.scroll_offset(list), (0.0, 30.0));
        // Out of the order, an element focused by a script is where Tab goes on from.
        let s = id(&doc, "s");
        assert!(step(&mut doc, |d| d.focus(U, Some(s), FocusFrom::Script)));
        assert_eq!(
            step(&mut doc, |d| d.key_down(U, Key::Tab, false)),
            KeyOutcome::Focused(id(&doc, "e"))
        );
        // What can't be focused isn't.
        let n = id(&doc, "n");
        assert!(!doc.is_focusable(n));
        assert!(!doc.is_focusable(id(&doc, "c")));
        assert!(!doc.is_focusable(id(&doc, "fallback")));
        assert!(!step(&mut doc, |d| d.focus(U, Some(n), FocusFrom::Script)));
        assert_eq!(doc.focused(U), Some(id(&doc, "e")));
    }

    /// `:focus-within` is on the focused element and its ancestors only, `:focus-visible` only for focus from the
    /// keyboard (or a script after it), and disabling the focused element takes the focus away.
    #[test]
    fn focus_states() {
        let mut doc = Document::from_html("tab.html", TAB);
        doc.update(viewport());
        let (top, a, d) = (id(&doc, "top"), id(&doc, "a"), id(&doc, "d"));
        step(&mut doc, |doc| doc.focus(U, Some(a), FocusFrom::Keyboard));
        assert!(has(&doc, top, ElementState::FOCUS_WITHIN) && has(&doc, a, ElementState::FOCUS_WITHIN));
        assert!(has(&doc, a, ElementState::FOCUS) && has(&doc, a, ElementState::FOCUS_VISIBLE));
        step(&mut doc, |doc| doc.focus(U, Some(d), FocusFrom::Keyboard));
        assert!(!has(&doc, top, ElementState::FOCUS_WITHIN));
        assert!(!has(&doc, a, ElementState::FOCUS) && !has(&doc, a, ElementState::FOCUS_VISIBLE));
        // A click on a button focuses it, unshown; on nothing focusable, takes the focus away.
        let r = doc.element_rect(a).unwrap();
        let got = step(&mut doc, |doc| doc.focus_at(U, r.x + 5.0, r.y + 5.0));
        assert_eq!(got, Some(a));
        assert!(has(&doc, a, ElementState::FOCUS) && !has(&doc, a, ElementState::FOCUS_VISIBLE));
        // A script's focus after the pointer's isn't shown either; after the keyboard's it is.
        step(&mut doc, |doc| doc.focus(U, Some(d), FocusFrom::Script));
        assert!(!has(&doc, d, ElementState::FOCUS_VISIBLE));
        step(&mut doc, |doc| doc.key_down(U, Key::Tab, false));
        step(&mut doc, |doc| doc.focus(U, Some(d), FocusFrom::Script));
        assert!(has(&doc, d, ElementState::FOCUS_VISIBLE));
        // Focused again, shown as it is, nothing changes.
        assert!(!doc.focus(U, Some(d), FocusFrom::Keyboard));
        assert_eq!(step(&mut doc, |doc| doc.focus_at(U, 390.0, 290.0)), None);
        assert!(!has(&doc, d, ElementState::FOCUS) && !has(&doc, top, ElementState::FOCUS_WITHIN));
        // Disabled while focused, it loses the focus.
        step(&mut doc, |doc| doc.focus(U, Some(a), FocusFrom::Keyboard));
        step(&mut doc, |doc| doc.set_attr(a, "disabled", Some("")));
        assert_eq!(doc.focused(U), None);
        assert!(!has(&doc, a, ElementState::FOCUS) && !has(&doc, top, ElementState::FOCUS_WITHIN));
    }

    /// Enter activates a button or a link, Space a button once it's let go (pressing it meanwhile), and neither
    /// anything else.
    #[test]
    fn activation() {
        let mut doc = Document::from_html("tab.html", TAB);
        doc.update(viewport());
        let (a, l, e) = (id(&doc, "a"), id(&doc, "l"), id(&doc, "e"));
        step(&mut doc, |doc| doc.focus(U, Some(a), FocusFrom::Keyboard));
        assert_eq!(
            step(&mut doc, |doc| doc.key_down(U, Key::Enter, false)),
            KeyOutcome::Activated(a)
        );
        assert_eq!(
            step(&mut doc, |doc| doc.key_down(U, Key::Space, false)),
            KeyOutcome::Pressed
        );
        assert!(has(&doc, a, ElementState::ACTIVE) && has(&doc, id(&doc, "top"), ElementState::ACTIVE));
        assert_eq!(
            step(&mut doc, |doc| doc.key_up(U, Key::Space)),
            KeyOutcome::Activated(a)
        );
        assert!(!has(&doc, a, ElementState::ACTIVE));
        // Focus moving away while Space is down lets the button go, unactivated.
        step(&mut doc, |doc| doc.key_down(U, Key::Space, false));
        step(&mut doc, |doc| doc.key_down(U, Key::Tab, false));
        assert!(!has(&doc, a, ElementState::ACTIVE));
        assert_eq!(step(&mut doc, |doc| doc.key_up(U, Key::Space)), KeyOutcome::Ignored);
        step(&mut doc, |doc| doc.focus(U, Some(l), FocusFrom::Keyboard));
        assert_eq!(doc.key_down(U, Key::Enter, false), KeyOutcome::Activated(l));
        assert_eq!(doc.key_down(U, Key::Space, false), KeyOutcome::Ignored);
        step(&mut doc, |doc| doc.focus(U, Some(e), FocusFrom::Keyboard));
        assert_eq!(doc.key_down(U, Key::Enter, false), KeyOutcome::Ignored);
        // A link's rect is what its text covers, inside its paragraph's.
        let r = doc.element_rect(l).unwrap();
        assert!(r.w > 10.0 && r.w < 100.0 && r.h > 10.0 && r.h < 30.0, "{r:?}");
    }

    /// The arrow keys move the focus to the nearest element that way, in line first.
    #[test]
    fn arrows_move_by_direction() {
        let mut html = String::from(
            r#"<html><head><style>
            body { margin: 0 }
            .g { display: grid; grid-template-columns: 50px 50px 50px; gap: 10px }
            button { width: 50px; height: 20px; padding: 0; border: 0 }
            </style></head><body><div class="g">"#,
        );
        for i in 0..9 {
            html += &format!(r#"<button id="b{i}">{i}</button>"#);
        }
        html += "</div></body></html>";
        let mut doc = Document::from_html("grid.html", &html);
        doc.update(viewport());
        let b = |doc: &Document, i: usize| id(doc, &format!("b{i}"));
        // Nothing focused: the keys are the host's.
        assert_eq!(doc.key_down(U, Key::Down, false), KeyOutcome::Ignored);
        for (from, key, to) in [
            (4, Key::Up, Some(1)),
            (4, Key::Down, Some(7)),
            (4, Key::Left, Some(3)),
            (4, Key::Right, Some(5)),
            (2, Key::Down, Some(5)),
            (6, Key::Right, Some(7)),
            (0, Key::Left, None),
            (0, Key::Up, None),
            (8, Key::Down, None),
        ] {
            let f = b(&doc, from);
            step(&mut doc, |doc| doc.focus(U, Some(f), FocusFrom::Keyboard));
            let got = step(&mut doc, |doc| doc.key_down(U, key, false));
            let want = to.map_or(KeyOutcome::Ignored, |t| KeyOutcome::Focused(b(&doc, t)));
            assert_eq!(got, want, "{from} {key:?}");
        }
        // With the one beside it disabled, the nearest that way is diagonal.
        let (b4, b5) = (b(&doc, 4), b(&doc, 5));
        step(&mut doc, |doc| doc.set_attr(b5, "disabled", Some("")));
        step(&mut doc, |doc| doc.focus(U, Some(b4), FocusFrom::Keyboard));
        let got = step(&mut doc, |doc| doc.key_down(U, Key::Right, false));
        assert!(
            got == KeyOutcome::Focused(b(&doc, 2)) || got == KeyOutcome::Focused(b(&doc, 8)),
            "{got:?}"
        );
    }

    /// Users hover, press and focus apart: an element stays `:hover` until every pointer over it has left, and
    /// each user's keys move their own focus. `:hover-by(n)` and the others style one user's.
    #[test]
    fn users_act_apart() {
        let html = r#"<html><head><style>
            body { margin: 0 }
            button { display: block; width: 80px; height: 30px; padding: 0; border: 0 }
            button:hover-by(1) { color: red }
            button:hover-by(2) { background: blue }
            button:active-by(2) { background: navy }
            button:focus-by(2) { outline: 2px solid green }
            .p:focus-within-by(1) { background: #eee }
        </style></head><body><div class="p" id="p"><button id="a">A</button><button id="b">B</button></div>
        <button id="c">C</button></body></html>"#;
        let mut doc = Document::from_html("users.html", html);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        doc.update(viewport());
        let (p1, p2) = (User::FIRST, User::new(2).unwrap());
        assert_eq!(
            (User::new(0), User::new(9), User::new(8).map(User::number)),
            (None, None, Some(8))
        );
        let (p, a, b, c) = (id(&doc, "p"), id(&doc, "a"), id(&doc, "b"), id(&doc, "c"));
        let users = |doc: &Document, n: NodeId, s: ElementState| doc.tree().node(n).users.get(s);

        // Both pointers on one button; it's hovered until both have left it.
        step(&mut doc, |d| d.set_hovered(p1, Some(a)));
        step(&mut doc, |d| d.set_hovered(p2, Some(a)));
        assert_eq!(users(&doc, a, ElementState::HOVER), 0b11);
        step(&mut doc, |d| d.set_hovered(p1, Some(b)));
        assert!(has(&doc, a, ElementState::HOVER) && has(&doc, b, ElementState::HOVER));
        assert_eq!(
            (users(&doc, a, ElementState::HOVER), users(&doc, p, ElementState::HOVER)),
            (0b10, 0b11)
        );
        step(&mut doc, |d| d.set_hovered(p2, None));
        assert!(!has(&doc, a, ElementState::HOVER) && has(&doc, p, ElementState::HOVER));
        assert_eq!((doc.hovered(p1), doc.hovered(p2)), (Some(b), None));

        // Presses: active until every user lets go.
        step(&mut doc, |d| d.set_pressed(p1, Some(b)));
        step(&mut doc, |d| d.set_pressed(p2, Some(b)));
        step(&mut doc, |d| d.set_pressed(p1, None));
        assert_eq!(users(&doc, b, ElementState::ACTIVE), 0b10);
        assert!(has(&doc, b, ElementState::ACTIVE));
        step(&mut doc, |d| d.set_pressed(p2, None));
        assert!(!has(&doc, b, ElementState::ACTIVE));

        // Each user's Tab moves their own focus; two can focus one button.
        assert_eq!(
            step(&mut doc, |d| d.key_down(p1, Key::Tab, false)),
            KeyOutcome::Focused(a)
        );
        assert_eq!(
            step(&mut doc, |d| d.key_down(p2, Key::Tab, false)),
            KeyOutcome::Focused(a)
        );
        assert_eq!(users(&doc, a, ElementState::FOCUS), 0b11);
        assert_eq!(
            step(&mut doc, |d| d.key_down(p2, Key::Down, false)),
            KeyOutcome::Focused(b)
        );
        assert_eq!(
            step(&mut doc, |d| d.key_down(p2, Key::Tab, false)),
            KeyOutcome::Focused(c)
        );
        assert_eq!((doc.focused(p1), doc.focused(p2)), (Some(a), Some(c)));
        assert!(has(&doc, a, ElementState::FOCUS) && has(&doc, c, ElementState::FOCUS));
        assert_eq!(users(&doc, p, ElementState::FOCUS_WITHIN), 0b01);

        // Keys act on their user's focus alone.
        assert_eq!(doc.key_down(p1, Key::Enter, false), KeyOutcome::Activated(a));
        assert_eq!(
            step(&mut doc, |d| d.key_down(p2, Key::Space, false)),
            KeyOutcome::Pressed
        );
        assert_eq!(users(&doc, c, ElementState::ACTIVE), 0b10);
        assert_eq!(step(&mut doc, |d| d.key_up(p1, Key::Space)), KeyOutcome::Ignored);
        assert_eq!(step(&mut doc, |d| d.key_up(p2, Key::Space)), KeyOutcome::Activated(c));
        assert!(!has(&doc, c, ElementState::ACTIVE));

        // A button disabled under both users' focus loses both.
        step(&mut doc, |d| d.focus(p2, Some(a), FocusFrom::Script));
        step(&mut doc, |d| d.set_attr(a, "disabled", Some("")));
        assert_eq!((doc.focused(p1), doc.focused(p2)), (None, None));
        assert!(!has(&doc, a, ElementState::FOCUS) && !has(&doc, p, ElementState::FOCUS_WITHIN));
    }
}
