//! The clipboard copy and paste go through: one the host gives in [`Options::clipboard`](crate::Options::clipboard),
//! or the window's own, the system's where there is one.

use std::fmt;
use std::sync::{Arc, Mutex};

use sprig_document::Clipboard;

/// A clipboard the window copies to and pastes from, kept across reloads of the page. Give one in
/// [`Options::clipboard`](crate::Options::clipboard) to use your own (an engine's, an app framework's, a test's) in place of the system's:
///
/// ```
/// use sprig_host::{Clipboard, Options, SharedClipboard};
///
/// #[derive(Default)]
/// struct Mine(String);
///
/// impl Clipboard for Mine {
///     fn get_text(&mut self) -> Option<String> {
///         (!self.0.is_empty()).then(|| self.0.clone())
///     }
///     fn set_text(&mut self, text: &str) {
///         self.0 = text.to_owned();
///     }
/// }
///
/// let options = Options { clipboard: Some(SharedClipboard::new(Mine::default())), ..Options::default() };
/// # let _ = options;
/// ```
///
/// Clones share one clipboard, so the host can keep a clone to read what the page copied or to put text on it.
#[derive(Clone)]
pub struct SharedClipboard(Arc<Mutex<dyn Clipboard>>);

impl SharedClipboard {
    /// Shares `clipboard`.
    pub fn new(clipboard: impl Clipboard + 'static) -> SharedClipboard {
        SharedClipboard(Arc::new(Mutex::new(clipboard)))
    }
}

impl fmt::Debug for SharedClipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SharedClipboard")
    }
}

impl Clipboard for SharedClipboard {
    fn get_text(&mut self) -> Option<String> {
        self.0.lock().ok()?.get_text()
    }

    fn set_text(&mut self, text: &str) {
        if let Ok(mut clipboard) = self.0.lock() {
            clipboard.set_text(text);
        }
    }
}

/// The clipboard a window uses when it isn't given one: the system's, opened when first used (with the
/// `system-clipboard` feature), or where there's none to open (no display server, say), one of its own.
#[derive(Default)]
pub(crate) struct WindowClipboard {
    /// The system's, once opened; `None` before, and for good if it couldn't be.
    #[cfg(feature = "system-clipboard")]
    system: Option<arboard::Clipboard>,
    #[cfg(feature = "system-clipboard")]
    tried: bool,
    /// What was copied last, for when there's no system clipboard.
    own: String,
}

impl WindowClipboard {
    #[cfg(feature = "system-clipboard")]
    fn system(&mut self) -> Option<&mut arboard::Clipboard> {
        if !self.tried {
            self.tried = true;
            self.system = arboard::Clipboard::new().ok();
        }
        self.system.as_mut()
    }
}

impl Clipboard for WindowClipboard {
    fn get_text(&mut self) -> Option<String> {
        #[cfg(feature = "system-clipboard")]
        if let Some(system) = self.system() {
            return system.get_text().ok().filter(|t| !t.is_empty());
        }
        (!self.own.is_empty()).then(|| self.own.clone())
    }

    fn set_text(&mut self, text: &str) {
        #[cfg(feature = "system-clipboard")]
        if let Some(system) = self.system()
            && system.set_text(text).is_ok()
        {
            return;
        }
        self.own.clear();
        self.own.push_str(text);
    }
}
