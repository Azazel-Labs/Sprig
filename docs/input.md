# Input

Every host hands Sprig its input the same way, whether it's the bundled window (`sprig::window`), the web
playground or your engine: one call, `Document::input(user, Input) -> Response`, as the events come. Sprig does
what a browser would with each one (hover, press, click, focus, scroll, fling, edit, compose) and says what it
did, so your engine can pass on what the UI didn't take.

```rust
use sprig::{Button, Document, Input, KeyEvent, Modifiers, Pointer, User};

let r = doc.input(User::FIRST, Input::PointerMove(Pointer::mouse(x, y)));
if !r.taken {
    // The pointer isn't over the UI: the game's to aim with.
}
let r = doc.input(User::FIRST, Input::PointerDown { pointer: Pointer::mouse(x, y), button: Button::Primary });
let r = doc.input(User::FIRST, Input::Key(KeyEvent::down("a", "KeyA").with_mods(Modifiers::NONE)));
let r = doc.input(User::FIRST, Input::Text("a"));
```

Positions are CSS pixels on the page (divide device pixels by your scale, and add your own scroll if you scroll
the page as a whole). Up to eight users (players at one screen) each have their own pointer, press, focus,
carets and keyboard.

## Native renderer selection

The bundled host uses the same document and input path for both renderers. In Rust, enable `window-software`
for a native CPU window with no wgpu dependency; add `window` to include the GPU renderer as well. Set
`sprig::window::Options { renderer: sprig::window::Renderer::Software, event_driven: true, ..Default::default() }`
to explicitly draw CPU pixels and sleep when idle. `Renderer::Auto` uses the GPU when compiled in and falls
back to software on initialization error; `Renderer::Gpu` requires successful GPU initialization. A backend
must be compiled in to select it. Runtime device-loss switching is not yet supported.

The CLI includes both: `sprig view page.html --renderer software --event-driven`. `--one-thread` keeps the
page and rendering on the window thread; otherwise both backends use the page/render pipeline. Enable
`inspector` for Ctrl+Shift+W on either renderer, and omit it in shipping builds. Text input, IME, focus and
clipboard continue through the same host logic; apps still supply their own callbacks and repaint requests.

Software presentation uses softbuffer to put opaque SDR RGB pixels in the native window. No GPU API is
initialized by explicit software selection. `vsync` and GPU atlas budgets configure the GPU backend only.
A `<canvas>` host draw or an external texture without CPU reference pixels returns an error: give the host
CPU-renderable image content for those views. There is no silent blank placeholder for unsupported content.

## What a response says

- `taken`: the UI kept it. A pointer over an element (not just the page's background), a button down on one, a
  key that did something, text going into a field. What isn't taken is the game's.
- `outcome`: what happened that's yours to act on: `Activated` (a button or link), `Edited` and `Submitted`
  (a field), `Focused`, `Copied`, `Cut`, `Paste`, `Scrolled`, `Caret`, `Pressed`. The enum is
  `#[non_exhaustive]`: match what you use and let the rest go.
- `unscrolled`: of a scroll (a wheel, a finger's drag, a pan), what no scroll container took. Scroll your view of
  the page by it, or pass it on to the game's camera.
- `gesture`: a pinch's scale and rotation, for you to zoom or turn by. With `taken`, the element under it has a
  `touch-action` without `pinch-zoom`: it wants the pinch for itself.

Advance `Document::set_time` before processing input after an idle period, and before each scheduled update.
It also runs flings, a held gamepad direction's repeat and the right stick's scrolling. While those move,
`is_animating` is true. What they scroll past the page comes from `take_unscrolled()`.

A game can update its UI each frame; an unchanged document reuses its work and uploads nothing. A desktop app
can instead sleep when idle, saving update, rendering and presentation work. Keep advancing the clock and
drawing while `is_animating()` is true, including CSS animations, transitions and timed input. Wake for input,
OS repaint/resize, host data changes and app-owned timers. Incremental updates alone do not make an event loop sleep.

### Waking the bundled window

Use `sprig view page.html --event-driven`, or enable `Options::event_driven`. To wake from background work or
request a future frame, attach a `RepaintHandle`:

```rust
use sprig::window::{Options, RepaintHandle};
use std::time::Duration;

let repaint = RepaintHandle::new();
let options = Options {
    event_driven: true,
    repaint: Some(repaint.clone()),
    ..Options::default()
};
// Pass options to sprig::window::run_app. Keep a clone in the app or its workers.
// After publishing a result through your channel/shared state:
repaint.request();
// From the app callback, schedule the next update for a clock or other app timer:
repaint.request_after(Duration::from_secs(1));
```

The earliest request wins; later requests do not postpone it. `request_at(Instant)` accepts an absolute
monotonic deadline. Requests may coalesce into one frame, so schedule the next timer again from the callback
when needed. Ordinary input frames preserve a future deadline. The callback always runs on the document's
owner thread; the handle does not permit changing a document concurrently. Before startup requests queue;
after shutdown they return `false`. One handle attaches to one running window. Both threading models use
the existing window event loop's timer, with no extra timer thread. `run_app` has no file polling timer;
live-reloaded markup still checks files every 100 ms.

## Pointers: mouse, touch, pen

`Pointer` carries a kind (`Mouse`, `Touch`, `Pen`, `Eraser`, `Other`), an id, the position, and what the device
knows: pressure, tilt, twist, contact size, and the event's time in seconds (`at_time`; without it, the
document's clock). Send `PointerMove`, `PointerDown`, `PointerUp`, `PointerLeave` (out of the window) and
`PointerCancel` (the system took it: no click).

- A mouse or pen hovers, presses what it goes down on (and focuses it), and clicks on release over the same
  element. In a field it drags a selection, and a double click selects a word, a triple click everything. On a
  scrollbar it drags the thumb, and pressing the lane beside the thumb pages toward it.
- A touch doesn't hover. It presses where it lands, and a tap focuses and clicks. Past a slop of 1/12 inch (8 px on a screen of CSS's inch; see
  [Screen density](#screen-density-inches-on-the-glass)) it scrolls the
  scroll container it landed in, when that element's `touch-action` allows the axis, and flings on when let go
  moving. Otherwise (`touch-action: none`, say, on a drawing surface or a virtual joystick) it's a drag that
  hovers and presses as it goes. A second finger turns both into a pan and pinch.
- A finger covers more than the point the screen reports, so a touch that lands just beside a small button, on
  nothing that takes taps, presses the button (touch adjustment, as browsers do for taps). See below.
- `doc.pointer(user)` and `doc.pointers(user)` give back where each pointer is, its pressure and tilt, and whether
  it's down, for a drawing surface to read.

**Touch adjustment.** When a touch goes down on nothing that takes taps, Sprig looks around its point for what
does: a button, a link with an `href`, a field or select, a `<label>` for a checkbox or radio button, an open
select's option, or anything with a `tabindex` or `draggable="true"`. How far it looks is the contact the host
reported (`Pointer::with_size`, half its width and height each way; the web host passes Pointer Events'
`width` and `height`), at most twice the default; with no size (1 by 1, as `Pointer::touch` and browsers leave it)
it's about 4 mm on the glass by the [screen's density](#screen-density-inches-on-the-glass), or 12 CSS pixels
while that's unknown. Of what that area covers, the one nearest the point wins (the larger part covered breaks a
tie, then document order), at the point of it nearest the touch that hit testing really reaches there, so what's
covered by something else, clipped by a scroll container or `pointer-events: none` isn't taken. The touch's point
isn't moved toward anything (the system has already corrected it); the area only says where to look.

- A touch that lands on something that takes taps (or inside it) keeps it, however near another's edge it is.
- It's decided as the touch goes down. The press (`:active`), the tap's focus and click, a slider's drag along it
  and the press's and drag's events go to what it was moved onto. Scrolling, `touch-action`, pans and pinches go
  by where the touch really is, so a touch adjusted onto a button in a list still scrolls the list.
- A mouse and a pen are never adjusted.
- `EventKind::TouchAdjusted { x, y }` is logged on the element just before its `Press`, with where the touch
  really was; the `Press` has the point it was moved to. The inspector's event history shows it.
- `doc.set_touch_adjustment(false)` turns it off (`sprig_document_set_touch_adjustment` from C), for a host whose
  touches are already exact. Live reload keeps the setting.

**Selecting text on the page.** Outside fields, the page is unselectable, as an app's UI usually is, but its
text blocks aren't: the user-agent sheet gives `html`, buttons and fields `user-select: none` and `p`, `h1` to
`h6`, `li` and `label` `user-select: text`. Change either with `user-select` (`none`, `text`, or `auto` for the
parent's). Over selectable text a mouse or pen drags a selection, a double click selects a word and a triple
click the whole paragraph; the cursor shows `text`. A drag that selects something doesn't click: a link dragged
over isn't followed. Outside a field, Ctrl+A selects all the selectable text and Ctrl+C copies it (`Copied`, with
the element the text flows in). Each user has their own selection, drawn in their color. Read it with
`doc.page_selection(user)` and take it away with `doc.clear_page_selection(user)`. Touch doesn't select yet.

Pass the system's touchpad gestures, if it has them, as `Input::Gesture` (a pan, scale and rotation about a
point), and the wheel as `Input::Wheel` in CSS pixels, positive down. The pointer's cursor is `doc.cursor(user)`,
a CSS cursor name (`default`, `pointer`, `text`, `grab`, …) to show.

## Selecting list-box ranges

In a `<select multiple>` or `<select size="...">`, mouse and pen drags select visible option rows.
A multiple list selects the range from the pressed option; Shift uses that user's previous anchor.
Ctrl or Command adds a range when the pressed option was unselected, or removes it when selected.
Shrinking the range restores the starting selection outside it. Modifiers are captured at pointer down;
Ctrl/Command takes precedence over Shift. Single lists choose only the current enabled option.
Disabled options/groups and hidden rows are skipped. Users have separate anchors and pointer captures;
the control's selected values remain shared, so concurrent edits are applied in input order.

A press without a drag keeps Sprig's existing click-on-release behavior. Movement beyond the configured
drag distance starts selection; release does not also click or toggle. Escape, pointer cancellation and
window blur stop the gesture, retaining its last selection. Removing its anchor, disabling/hiding the
control or changing its selection mode cancels it; rebuilding labels preserves valid option identities.
Touch retains tap selection and drag scrolling rather than selecting ranges.

Dragging above/below the list autoscrolls its viewport, including through disabled rows. Supply the host
clock with `set_time` while `is_animating()` is true, then update as usual. Scrolling sleeps at its limit,
when the pointer returns inside, and on release/cancellation. Each selection change emits `Edited`, including
clock-driven changes; C hosts use the existing pointer, time and selected-option APIs. This is Sprig's desktop
interaction policy within HTML's [select model](https://html.spec.whatwg.org/multipage/form-elements.html#the-select-element),
not a claim that every platform's native select uses the same gestures or event timing.

## Keys, on any layout

Send keys named as the web names them: `key` is what the key means on the user's layout ("a", "ф", "@",
"Enter", "ArrowLeft", "Dead"), `code` where it is on the keyboard ("KeyA", "Digit2"). Most engines and windowing
libraries already have both; the bundled window maps winit's. Then send what the key typed, if anything, as
`Input::Text`, unless it was a shortcut (`Modifiers::shortcut()`).

- Shortcuts follow the letter's place when the layout's letter isn't Latin, so Ctrl+A is select-all on a Cyrillic
  layout too. AltGr (Ctrl+Alt on Windows) types rather than shortcuts.
- Ctrl or Alt (Option) with the arrows moves by word, Ctrl+Backspace deletes one; Command+Left and Right go to
  the ends. Ctrl+C, X and V, and Windows' Shift+Delete, Ctrl+Insert and Shift+Insert, copy, cut and paste.
- A key named "Unidentified" is read by its `code`.
- On a focused slider, the arrows move it by its `step`, Page Up and Down by a tenth of its range, Home and End
  to its ends; on a radio button they move the check, and the focus, through its group. Space toggles a checkbox
  as it presses a button: on the way up. Each change is `Edited`.
- On a focused select, the arrows choose the option before or after (skipping disabled ones), Home and End the
  first and last; Space or Enter opens its list. Open, the arrows, Home and End move the highlighted option
  (class `active`), Enter or Space chooses it (`Edited`), and Escape closes the list. Tab closes it and moves
  the focus on.
- On selects and list boxes, `Input::Text` searches the displayed label (including an option's `label`
  attribute), skipping disabled options/groups. Rapid text extends a prefix using Unicode lowercase characters; repeating a
  single character cycles matches and wraps. Closed selects and list boxes choose the match (`Edited`);
  open pickers highlight it until Enter/Space commits it. A multiple list chooses only the match, like an
  unmodified arrow key. Unmatched text is taken without changing the choice.
  Each user has their own search, expiring after one second on `Document::set_time`'s clock. Advance that
  clock before input, even when no animation is playing. The bundled window and playground do this;
  custom web hosts can call `Playground::set_time` without drawing. Focus changes, pointer presses, navigation and
  window blur reset the search. A physical Space extends a pending prefix; after expiry it activates as
  usual. `Input::Nav` Space always activates. Send committed text even when `text_input()` is `None`;
  preedit composition does not search. C hosts use the existing `sprig_document_text` entry point.
  Matching lowercases Unicode characters and ignores leading label whitespace; it does not perform
  full Unicode case folding, locale-specific collation, accent folding or Unicode normalization. This follows the
  [APG listbox type-ahead pattern](https://www.w3.org/WAI/ARIA/apg/patterns/listbox/#keyboardinteraction),
  with Sprig's explicit timeout and multi-selection policy.
- In a textarea, Enter types a line break (`Edited`; with the on-screen keyboard it opens the keyboard, as in a
  field). Up and Down move the caret a line, as near its x as that line has; on the first line Up goes to the
  start, and from there it moves the focus as it would elsewhere (Down likewise to the end), so a d-pad can
  leave. Home and End go to the ends of the caret's line.
- Arrows move the focus by direction; Tab and Shift+Tab in order; Enter and Space activate. When the focus can't
  move, the arrows, Page Up and Down, Home, End and Space scroll the scroll container of the focus or the
  pointer (`Scrolled`). Otherwise they're `Ignored`, yours to scroll with.
- Every navigation key that goes down is logged too, as `EventKind::Key { key, shift }` on the focused element,
  for a widget that moves through its own items. Inside an element with `navkeys="app"` (a tree view, a list
  box), arrows, Home/End and PageUp/PageDown do nothing else: the focus stays, and the widget acts on them.
  Native fields and controls still handle their own keys first, including text-caret Home/End.
- Inside an element with `navkeys="dpad"` (a game's settings menu), a slider, a closed drop-down and a radio
  button keep Left and Right, and Up and Down move the focus on, as a pad's d-pad does (into a radio group at
  its checked button, as Tab enters it); so do a one-line text
  field's, unless its on-screen keyboard is open. With nowhere to go, they're `Pressed` and the control is left
  alone. Left and Right turn a checkbox off and on, and keep the focus on it. Enter, a pad's confirm button,
  toggles a checkbox or radio button too. A text area keeps its arrows.
- Committed text inside `navkeys="app"` is logged as `EventKind::Text { text, time }` for the focused
  custom control, after native fields and selects have taken their input. The text is an owned `Arc<str>`;
  cloned events remain valid after update or document destruction. `Event` and `EventKind` are `Clone`,
  no longer `Copy`. The timestamp is the document clock at input, even if several inputs are read later.
  Empty text, control characters and composition preedit do not produce custom text events. This does not
  enable an on-screen keyboard. [Menu controllers](menus.md) use it for type-ahead.
  C readers receive `SPRIG_EVENT_TEXT`, `SPRIG_EVENT_KEY` and `SPRIG_EVENT_CONTEXT_MENU` through
  `sprig_document_event`; key operations use `SPRIG_NAV_*`. `SprigEvent.text` is a length-delimited UTF-8
  view, without a NUL terminator, valid until document update, log disable or destruction. Copy it to retain
  it. Recompile C hosts against the updated header: `SprigEvent` now has key/shift/text/time fields.
- The secondary button (a right click, a pen's barrel button) logs `EventKind::ContextMenu { x, y, keyboard: false }` on the
  element under it, where a context menu opens. `Document::modifiers(user)` says which modifier keys the user
  holds, for a click that adds to a selection. Context Menu and Shift+F10 log the same event with
  `keyboard: true` on the focused control, anchored to its drawn bottom-left corner after scrolling it into
  view, clamped to the viewport. This preserves pointer state, and lets menus suppress stationary hover
  while keyboard navigation is active. `Key::ContextMenu` is the equivalent semantic navigation operation.
  C exports the origin in `SprigEvent.keyboard`; `SPRIG_NAV_CONTEXT_MENU` names the navigation key.
  Use the regenerated header. No built-in operating-system context menu is supplied; the host/front end
  handles the request. [Menu input](menus.md) describes focus restoration and modifier/repeat rules.

If your engine has its own key names, `Input::Nav { key, down, shift }` takes Sprig's (`Key::Tab`,
`Key::WordLeft`, `Key::Copy`, …) directly.

## Directional focus routes (draft CSS UI)

The [CSS UI 4 working draft](https://www.w3.org/TR/css-ui-4/#nav-dir) defines `nav-up`, `nav-right`,
`nav-down` and `nav-left`. These are draft features, not a browser-wide compatibility baseline. For example:

```css
#inventory { nav-right: #equipment; nav-left: #inventory }
#equipment { nav-left: #inventory; nav-down: #description }
```

Each property defaults to `auto` (geometric navigation), is not inherited, and accepts an ID followed by
optional `current`, `root` or a quoted frame name. IDs are case-sensitive; the first match in tree order wins.
Sprig documents have no child-frame hierarchy: each is its own root, and nonexistent named frames fall back to
`current`, as the draft specifies. Routes never search another document, even one sharing a `FocusDomain`.

A self-route holds focus and consumes that direction without scrolling. A missing, disabled, hidden or
unreachable target falls back to geometric navigation. Hidden ancestors and fallback children of replaced
content are excluded. A negative `tabindex` can be an explicit target. An ordinary enabled element can also
receive focus through a route without acquiring a `tabindex`: it matches `:focus` for that user until blur,
but is not added to automatic navigation or the Tab order. `Document::is_focusable` still describes ordinary
pointer/script eligibility. The route may change afterward without revoking that focus; removing, disabling
or hiding the target does revoke it. Live reload preserves this focus on a matching enabled element.

Text fields and controls consume their own keys first, and `navkeys="app"` keeps its application routing.
Routes work through Rust input, gamepad/d-pad navigation and the C keyboard APIs. Hosts must update the document
after style/tree changes before routing against its new styles and geometry. Each user's focus is independent.

CSS-wide resets, custom properties and `!important` apply normally. Keyframes and transitions with
`transition-behavior: allow-discrete` switch routes at 50% of eased progress. Input samples the current document
clock, including before its next paint update. Ordinary transitions change routes immediately. ID selectors
accept CSS escapes: `nav-right: #\31 \:target` targets `id="1:target"`. Missing cross-document/frame integration is not supplied by focus
domains; an engine that needs it must route between its documents explicitly.

## Text: your keyboard, the system's, or Sprig's

A field being typed into on your keyboard reports itself through `doc.text_input(user)`: the field, its box on
the page, the caret's box, and the keyboard it wants as `TextInputHints` (its mode, Enter key, capitalization,
autocorrection, and whether it's multiline or secret), from `inputmode`, `type`, `enterkeyhint`,
`autocapitalize` and `autocorrect`. The guide maps them to each platform's keyboard:
[keyboards a field asks for](guide.md#keyboards-a-field-asks-for).

- **An input method** (Chinese, Japanese, Korean, a phone's word suggestions). Turn the system's on while
  `text_input` is `Some` (off for a password), put its candidate window at the caret's box, and pass its
  composition as `Input::Compose { text, cursor }` and what it commits as `Input::Text`. The composition shows
  in the field, underlined (the `sprig-preedit` element: restyle it with CSS), and isn't in the field's value
  until it's committed. An empty composition takes it back.
- **A system keyboard or prompt** (a console's, a phone's). Open it with the field's hints and value when
  `text_input` becomes `Some`, and give back what the user typed with `doc.commit_text(user, value, submit)`.
  The box tells a phone's keyboard what to keep clear of.
- **Sprig's own on-screen keyboard.** `doc.set_keyboard_mode(user, KeyboardMode::OnScreen)`: a click or Enter on
  a field opens a keyboard of `sprig-key` elements for that user alone, driven by their d-pad, while other
  players keep playing, laid out for the field's mode (a digit pad, a phone pad, `@` for an email address). A
  field with `inputmode="none"` opens none. `text_input` is `None` for that user, so you open nothing. The d-pad
  moves over the keys, South presses one and East closes the keyboard; a real keyboard still types into the field while it's open
  (its arrows move the caret, not the keyboard's focus), so pass its `Input::Text` as always.

**Clipboard.** The easy way: plug yours in once, and Ctrl+C, Ctrl+X and Ctrl+V (and Shift+Delete, Shift+Insert)
just work, in fields and for text selected on the page:

```rust
struct SystemClipboard(arboard::Clipboard); // or your engine's, or the browser's

impl sprig::Clipboard for SystemClipboard {
    fn get_text(&mut self) -> Option<String> { self.0.get_text().ok() }
    fn set_text(&mut self, text: &str) { let _ = self.0.set_text(text); }
}

doc.set_clipboard(Some(Box::new(SystemClipboard(arboard::Clipboard::new()?))));
```

A paste then comes back as `Edited` (or `Caret` when the clipboard had nothing). An app's Edit menu or context
menu calls `doc.copy(user)`, `doc.cut(user)`, `doc.select_all(user)` and `doc.paste(user, text)`, which do what the
keys do (`cut` copies text selected on the page, which can't be cut). `sprig view` plugs in the system's
clipboard this way, so text moves between the page and other programs.

Without one plugged in, the outcomes tell you instead: `Copied` and `Cut` mean `doc.copied()` holds the text for
your clipboard (never a password's), from a field or the page, and `Paste` means the user asked to paste: send
your clipboard's text with `doc.paste(user, text)` (or as `Input::Text`). That suits a browser, whose clipboard
comes in its own `copy` and `paste` events.

## Gamepads

Send buttons as `Input::Pad { button, down }` and sticks as `Input::Axis { axis, value }` (-1 to 1, y down).
`PadButton::standard(i)` and `PadAxis::standard(i)` read the W3C standard mapping's numbering, which SDL,
browsers and most engines share.

- The d-pad and left stick move the focus, repeating while held. South (A, Cross) presses and activates; East (B,
  Circle) goes back, out of a field; West deletes and North types a space in a field; the bumpers step through
  the Tab order and the triggers page.
- The right stick scrolls what's focused or pointed at.
- Give each controller its own user and each player gets their own focus, carets and keyboard.

## Drag and drop

One system for both kinds of drag: an element dragged on the page, and the system's drag (files from the desktop,
text or a link from another program) coming over the window. Either way the page sees the same things.

```html
<div class="task" draggable="true" drag-type="task" id="t1">Write the docs</div>
<div class="column" dropzone="task" drop-action="move">...</div>
<div class="photos" dropzone="files image/*">Drop images here</div>
```

- `draggable="true"` lets the mouse or a pen drag the element once it moves 1/24 inch (4 px at CSS's inch) with the button down; a press
  that doesn't move is still a click. The element follows the pointer, painted alone like `set_offset`, and goes
  back when the drag ends (`drag-image="none"` keeps it in place). It carries one item of kind `drag-type`
  (`element` when left out) whose value is `drag-value` (its `id` when left out). `Document::set_drag_data`
  changes what it carries as it starts (a whole selection, say).
- `dropzone` makes an element a drop target for what its list names: `files`, `text`, `url`, a MIME type
  (`image/*`), an extension (`.png`), or a `drag-type`. Every item dragged has to match something on the list;
  an empty list takes anything. The innermost target under the pointer that takes it is where it would land.
- `drop-action="move"` on a target moves a page element dropped there into it: before the first of its draggable
  children that comes after the point it was let go, read across a row of them or down a column, or after the
  last of them. A board of cards, a list to reorder or an inventory works with no code; the drop is still
  reported, after the move. Any other value is an error.
- CSS shows it: `:dragging` on the element dragged, `:drop` (or `:drop(valid)`) on every target that takes
  what's dragged, while it's dragged, and `:drop(active)` on the one it would land on now.
- Events, in the log: `DragStart` and `DragEnd { dropped }` on the element dragged, `DragEnter` and `DragLeave`
  on targets as the pointer comes over and leaves them, and `Drop { x, y }` on the target it landed on.
  `Document::dropped(user)` has what was dropped and where, until the next update, and the drop's response is
  `KeyOutcome::Dropped(target)`.
- `Document::drag(user)` is the drag going on: where it came from (`DragSource::External` or
  `DragSource::Element(node)`), what it carries (`DragData`, a list of `DragItem`s, each a `DragKind` of file,
  text, URL or the page's own, with its MIME type, a file's name and path, and the text or value), where the
  pointer is and what it would land on. That's for inspecting a drag before it's dropped: a file drag over a
  scene, an asset browser deciding what a `.fbx` means.
- Escape, or the window losing the keyboard, calls a drag off: nothing drops, and the element goes back.

The host sends the system's drag: `Input::DragEnter { data, x, y }` as it comes over, `Input::DragOver` as it
moves, `Input::DragLeave` if it leaves, and `Input::Drop { data, x, y }`, with the data again when it knows more
at the drop (a browser tells files' types while they hover and their names only at the drop). The response's
`taken` says whether a target there takes it, for the cursor the host shows. The winit window and the playground
both do this; from C it's `sprig_document_drag` with `SprigDragItem`s. winit 0.30 says nothing of where a file
drag is, so the window takes it to be where the pointer was last seen and tells the drop at the first move after
it (within a tenth of a second).

## Development event history

The optional `event-trace` feature on `sprig-ui` enables `Document::trace_events()` without pulling in widgets
or a window. The `reflector` feature enables it automatically. Keep the returned `EventTrace` alive to observe input outcomes and CSS animation
notifications independently of the application log. It does not call `set_event_log`, consume `events()` or
change another reader's `EventCursor`. Its input history survives `update`; animation and transition events are captured during
live updates. Each observer and the application log keep independent animation cursors. Capture begins when attached, without replaying earlier input or animation starts.

Each observer retains 128 records, evicting the oldest and counting discarded records. Selector snapshots,
custom-control committed text, animation names and transition properties are limited to 256 characters and marked when shortened;
the application's own event payloads are unaffected. Native text fields report `Edited`, not their contents.
Records include the document clock, frame number, user (for input), raw target and nearest element. Removed
nodes keep their capture-time selector; generational IDs must still be checked before using a target.

`trace.snapshot_since(None)` reads the initial history; pass its revision on later calls to avoid copying an
unchanged history. `trace.set_paused(true)` freezes recording, and resume does not replay missed events.
`trace.clear()` affects only that observer. Dropping it stops capture; the document's normal event-log setting
is unchanged. The handle and snapshots may cross threads while the document remains owned by its page thread.
After replacing a document, attach a new observer; `trace.is_for(&document)` detects a different owner.

The Ctrl+Shift+W panel attaches and drops this automatically in Rust and engine samples. A manually mounted
`Reflector` calls `observe_events(&mut page)` once, `inspect(&page)` for page/selection changes, and
`refresh_events(&page)` even on frames without damage; apply resulting panel bindings with `update(&mut panel)`.
Shipping builds that omit the reflector and do not explicitly enable `event-trace` compile out the observer
state and capture code. Script-only mutations, raw platform messages and handler dispatch stacks are not
part of this history.

## Screen density: inches on the glass

A pixel isn't a length: a phone's CSS pixel can be half a monitor's. So how far a press moves before it drags, how
far a finger moves before it scrolls rather than taps, and how near two clicks land to count as a double click are
inches on the glass (`InputDistances`: 1/24, 1/12 and 1/24 of an inch by default), turned into CSS pixels by the
screen's density. Set them with `doc.set_input_distances` (a drag threshold of 0.15 inch for a touch-first app,
say).

`ScreenDensity` is how many CSS pixels make an inch on the screen the document is on, and how sure that is: a
`DensitySource` of `Measured` (from the screen's own report of its size), `Guessed` (an estimate from the kind of
device), or `Unknown`. It's always something to go by: unknown is CSS's inch of 96 pixels, which is what the scale
a system picks aims at. Tell the document with `doc.set_screen_density`; read it back with `doc.screen_density()`,
and turn inches into CSS pixels with `doc.inches(0.15)` for a gesture of your own.

- The winit window measures it and tells the document when it opens, when its scale changes and when it moves to
  another screen. On Windows it reads the monitor's EDID from the registry; on macOS it asks CoreGraphics for the
  display's size; on Linux it reads the EDID from `/sys/class/drm`. A size that disagrees with the screen's pixels
  (a projector's, an EDID giving an aspect ratio where its millimeters go) is thrown away, leaving it unknown. The
  window prints what it found; `Options::screen_density` overrides it.
- The browser has no way to know: the playground guesses 150 on a coarse pointer (a phone or tablet) and 96
  otherwise. A `density` message (`sprig_web::protocol::Message::Density`) and `sprig_web::screen_density`
  take what a page knows better.
- From C, `sprig_document_set_screen_density(doc, css_px_per_inch, SPRIG_DENSITY_MEASURED)` (or `_GUESSED`,
  `_UNKNOWN`), `sprig_document_screen_density`, `sprig_document_inches` and `sprig_document_set_input_distances`.
  `sprig_edid_size_mm` reads a screen's size from EDID bytes an engine already has, and `edid_size_mm` and
  `ScreenDensity::of_size` (pixels, millimeters, scale) do the same in Rust.
- On Android, `DisplayMetrics.xdpi` and `ydpi` are the panel's measured density in device pixels (divide by the
  scale, `density`); on iOS there's no API, and a table of models is the usual answer. Sprig's own helpers for
  them come with a mobile host; until then the host passes what it reads.

## When the window loses the keyboard

Send `Input::Blur`. Presses let go without clicking, held directions stop, a composition is taken back, and a drag
is called off.

## Many documents: focus domains

Each document keeps its own focus for each user until you put documents in a `FocusDomain`. Documents in one domain
share each user's focus, as one window's panels do. When an element is focused in one, that user's focus leaves
the others. Documents in another domain, or in none, keep their own. A game playing inside an editor (play in
editor) focuses its widgets without moving the editor's focus, though both are Sprig documents.

```rust
use sprig::{FocusDomain, FocusFrom, User};

let editor = FocusDomain::new();
outliner.join_focus_domain(&editor);
details.join_focus_domain(&editor);
game.join_focus_domain(&FocusDomain::new()); // or no domain: its own focus

details.focus(User::FIRST, Some(field), FocusFrom::Pointer);
assert_eq!(outliner.focused(User::FIRST), None); // taken at once
```

- `focused(user)` in the document that lost the focus says `None` at once. Its element stops matching `:focus`,
  and editing in it ends, at that document's next `update` or `input`.
- The domain doesn't route input; you decide which document gets a user's keys. Within a domain, send them to
  the document whose `focused(user)` is `Some`. `editor.is_focused(user)` says whether any of them has it.
- Users stay apart: user 2 focusing in one panel leaves user 1's focus in another alone.
- A domain is a cheap handle (clones are the same domain), safe to use from other threads. Joining keeps a
  user's focus only if no other document in the domain has it. `leave_focus_domain` keeps it as the document's
  own. A document that's dropped lets go of the focus, and live reload (`keep_state_from`) joins the old page's
  domain and takes over its focus.
- In C: `sprig_focus_domain_new`, `sprig_document_join_focus_domain` (null to leave), `sprig_document_focused`,
  `sprig_document_focus` and `sprig_focus_domain_is_focused`.

## Where to look

- `crates/sprig-host/src/lib.rs` maps winit's events (mouse, touch, touchpad gestures, keys, its IME, files dragged
  over the window) and keeps
  the system's input method at the caret.
- `crates/sprig-cli/src/playground.html` maps a browser's: Pointer Events, the wheel and pinches, keys, a hidden
  text box over the field being typed into (for the input method and a phone's keyboard), the clipboard's
  events, the drag and drop events, and `navigator.getGamepads()`.
- `crates/sprig-document/src/input/adjust.rs` is touch adjustment.
- `crates/sprig-document/src/drag.rs` is drag and drop, and `examples/drag.html` shows it.
- `crates/sprig-document/src/input/tests.rs` drives every kind of input against a page.
