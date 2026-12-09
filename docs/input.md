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

Call `Document::set_time` each frame as you already do: it also runs flings, a held gamepad direction's repeat
and the right stick's scrolling. While any of those move, `is_animating` is true. What they scroll past the page
comes from `take_unscrolled()`. Update every frame, as a game does: a frame where nothing changed finds nothing
to do and uploads nothing, so there's nothing to gain by sleeping, and a page that changes by itself (a caret
blinking) needs no wake-up call.

## Pointers: mouse, touch, pen

`Pointer` carries a kind (`Mouse`, `Touch`, `Pen`, `Eraser`, `Other`), an id, the position, and what the device
knows: pressure, tilt, twist, contact size, and the event's time in seconds (`at_time`; without it, the
document's clock). Send `PointerMove`, `PointerDown`, `PointerUp`, `PointerLeave` (out of the window) and
`PointerCancel` (the system took it: no click).

- A mouse or pen hovers, presses what it goes down on (and focuses it), and clicks on release over the same
  element. In a field it drags a selection, and a double click selects a word, a triple click everything. On a
  scrollbar it drags the thumb, and pressing the lane beside the thumb pages toward it.
- A touch doesn't hover. It presses where it lands, and a tap focuses and clicks. Past an 8 px slop it scrolls the
  scroll container it landed in, when that element's `touch-action` allows the axis, and flings on when let go
  moving. Otherwise (`touch-action: none`, say, on a drawing surface or a virtual joystick) it's a drag that
  hovers and presses as it goes. A second finger turns both into a pan and pinch.
- `doc.pointer(user)` and `doc.pointers(user)` give back where each pointer is, its pressure and tilt, and whether
  it's down, for a drawing surface to read.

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
- Arrows move the focus by direction; Tab and Shift+Tab in order; Enter and Space activate. When the focus can't
  move, the arrows, Page Up and Down, Home, End and Space scroll the scroll container of the focus or the
  pointer (`Scrolled`). Otherwise they're `Ignored`, yours to scroll with.

If your engine has its own key names, `Input::Nav { key, down, shift }` takes Sprig's (`Key::Tab`,
`Key::WordLeft`, `Key::Copy`, …) directly.

## Text: your keyboard, the system's, or Sprig's

A field being typed into on your keyboard reports itself through `doc.text_input(user)`: the field, its box on
the page, the caret's box, and its kind (`Text`, `Email`, `Url`, `Tel`, `Number`, `Search`, `Password`).

- **An input method** (Chinese, Japanese, Korean, a phone's word suggestions). Turn the system's on while
  `text_input` is `Some` (off for a password), put its candidate window at the caret's box, and pass its
  composition as `Input::Compose { text, cursor }` and what it commits as `Input::Text`. The composition shows
  in the field, underlined (the `sprig-preedit` element: restyle it with CSS), and isn't in the field's value
  until it's committed. An empty composition takes it back.
- **A system keyboard or prompt** (a console's, a phone's). Open it with the field's kind and value when
  `text_input` becomes `Some`, and give back what the user typed with `doc.commit_text(user, value, submit)`.
  The box tells a phone's keyboard what to keep clear of.
- **Sprig's own on-screen keyboard.** `doc.set_keyboard_mode(user, KeyboardMode::OnScreen)`: a click or Enter on
  a field opens a keyboard of `sprig-key` elements for that user alone, driven by their d-pad, while other
  players keep playing. `text_input` is `None` for that user, so you open nothing. The d-pad moves over the keys,
  South presses one and East closes the keyboard; a real keyboard still types into the field while it's open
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
keys do (`cut` copies text selected on the page, which can't be cut), and `doc.delete(user)` deletes what's
selected in a field. `sprig view` plugs in the system's clipboard this way, so text moves between the page and
other programs.

Without one plugged in, the outcomes tell you instead: `Copied` and `Cut` mean `doc.copied()` holds the text for
your clipboard (never a password's), from a field or the page, and `Paste` means the user asked to paste: send
your clipboard's text with `doc.paste(user, text)` (or as `Input::Text`). That suits a browser, whose clipboard
comes in its own `copy` and `paste` events.

**Find and replace.** `doc.find(user, "needle", FindOptions::default())` selects the next match after the user's
selection, going round past the end: in the field they're editing, or else in the text on the page they can
select, scrolling its scroll containers to show it. It returns the field or the element the match is in (for a
host that scrolls the page itself), or `None` when nothing matches. `FindOptions { backwards, match_case }` find
the one before, and match case. In a field, `doc.replace_next(user, needle, with, options)` replaces the selected
match and selects the next, and `doc.replace_all` replaces every one and says how many. A password is never
searched.

## Gamepads

Send buttons as `Input::Pad { button, down }` and sticks as `Input::Axis { axis, value }` (-1 to 1, y down).
`PadButton::standard(i)` and `PadAxis::standard(i)` read the W3C standard mapping's numbering, which SDL,
browsers and most engines share.

- The d-pad and left stick move the focus, repeating while held. South (A, Cross) presses and activates; East (B,
  Circle) goes back, out of a field; West deletes and North types a space in a field; the bumpers step through
  the Tab order and the triggers page.
- The right stick scrolls what's focused or pointed at.
- Give each controller its own user and each player gets their own focus, carets and keyboard.

## When the window loses the keyboard

Send `Input::Blur`. Presses let go without clicking, held directions stop, and a composition is taken back.

## Where to look

- `crates/sprig-host/src/lib.rs` maps winit's events (mouse, touch, touchpad gestures, keys, its IME) and keeps
  the system's input method at the caret.
- `crates/sprig-cli/src/playground.html` maps a browser's: Pointer Events, the wheel and pinches, keys, a hidden
  text box over the field being typed into (for the input method and a phone's keyboard), the clipboard's
  events, and `navigator.getGamepads()`.
- `crates/sprig-document/src/input/tests.rs` drives every kind of input against a page.
