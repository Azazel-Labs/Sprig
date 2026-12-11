//! Errors, strings and handles at the boundary: every entry point runs inside a guard, so a panic comes back as
//! [`SPRIG_ERROR_PANIC`] instead of unwinding into C, and its message is kept for [`sprig_last_error`].

use std::cell::RefCell;
use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// A status: [`SPRIG_OK`], or what went wrong. [`sprig_last_error`] has a message for the last failure.
pub type SprigStatus = u32;

/// It worked.
pub const SPRIG_OK: SprigStatus = 0;
/// A handle or pointer that must not be null was null.
pub const SPRIG_ERROR_NULL: SprigStatus = 1;
/// A string wasn't UTF-8.
pub const SPRIG_ERROR_UTF8: SprigStatus = 2;
/// A file couldn't be read.
pub const SPRIG_ERROR_IO: SprigStatus = 3;
/// A number was out of range: an index past the end, an unknown enum value.
pub const SPRIG_ERROR_RANGE: SprigStatus = 4;
/// Sprig panicked. The handle it panicked in is unusable from then on (its calls fail with
/// [`SPRIG_ERROR_STATE`]): free it and make another.
pub const SPRIG_ERROR_PANIC: SprigStatus = 5;
/// The call doesn't fit the handle's state: a core updated from a document that was never updated, or a handle a
/// panic left unusable.
pub const SPRIG_ERROR_STATE: SprigStatus = 6;
/// Bytes weren't what they were meant to be: an image file it can't read, or pixels of the wrong size.
pub const SPRIG_ERROR_FORMAT: SprigStatus = 7;

/// A string length that means the string ends at its first NUL byte, for C strings.
pub const SPRIG_NUL: usize = usize::MAX;

/// A UTF-8 view: `len` bytes from `ptr`. As an input, it borrows the host's bytes for the call; `SPRIG_NUL`
/// reads up to a NUL terminator. Returned views belong to Sprig and include a NUL byte after `len` bytes.
/// Each returning function says how long they stay valid. An empty view may have a null `ptr`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigStr {
    pub ptr: *const c_char,
    pub len: usize,
}

impl SprigStr {
    pub(crate) const EMPTY: SprigStr = SprigStr {
        ptr: std::ptr::null(),
        len: 0,
    };

    /// A view of `s`, which ends with a NUL byte that isn't counted.
    pub(crate) fn of_terminated(s: &str) -> SprigStr {
        debug_assert!(s.ends_with('\0'));
        SprigStr {
            ptr: s.as_ptr().cast(),
            len: s.len().saturating_sub(1),
        }
    }
}

/// What went wrong in a call: its status and a message.
#[derive(Debug)]
pub(crate) struct Fail {
    pub(crate) status: SprigStatus,
    pub(crate) message: String,
}

impl Fail {
    pub(crate) fn new(status: SprigStatus, message: impl Into<String>) -> Fail {
        Fail {
            status,
            message: message.into(),
        }
    }

    pub(crate) fn null(what: &str) -> Fail {
        Fail::new(SPRIG_ERROR_NULL, format!("{what} is null"))
    }

    pub(crate) fn range(message: impl Into<String>) -> Fail {
        Fail::new(SPRIG_ERROR_RANGE, message)
    }
}

thread_local! {
    /// The last failure on this thread: its status, and its message with a NUL byte after it.
    static LAST: RefCell<(SprigStatus, String)> = const { RefCell::new((SPRIG_OK, String::new())) };
}

/// Keeps `fail` as this thread's last failure, and returns its status.
fn remember(fail: Fail) -> SprigStatus {
    LAST.with(|last| {
        let mut last = last.borrow_mut();
        last.0 = fail.status;
        last.1.clear();
        last.1.push_str(&fail.message);
        last.1.push('\0');
    });
    fail.status
}

/// Keeps a panic's message as this thread's last failure, and returns [`SPRIG_ERROR_PANIC`].
fn remember_panic(payload: &(dyn std::any::Any + Send)) -> SprigStatus {
    let what = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a panic");
    remember(Fail::new(SPRIG_ERROR_PANIC, format!("Sprig panicked: {what}")))
}

/// Runs `f`, catching a panic. A failure or a panic becomes the thread's last failure, and its status the error.
pub(crate) fn run<T>(f: impl FnOnce() -> Result<T, Fail>) -> Result<T, SprigStatus> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(remember(e)),
        Err(payload) => Err(remember_panic(&*payload)),
    }
}

/// Propagates a nested boundary failure without losing its diagnostic.
pub(crate) fn last_failure(status: SprigStatus) -> Fail {
    LAST.with(|last| Fail::new(status, last.borrow().1.trim_end_matches('\0')))
}

/// Runs `f`, catching a panic: what it returns, or `fail` after a failure or a panic.
pub(crate) fn guard<T>(fail: T, f: impl FnOnce() -> Result<T, Fail>) -> T {
    run(f).unwrap_or(fail)
}

/// [`guard`] for a call that returns a status.
pub(crate) fn status(f: impl FnOnce() -> Result<(), Fail>) -> SprigStatus {
    run(f).err().unwrap_or(SPRIG_OK)
}

/// A handle whose calls a panic makes fail from then on.
pub(crate) trait Handle {
    /// What it's called in messages.
    const NAME: &'static str;
    /// Whether a panic left it unusable.
    fn poisoned(&mut self) -> &mut bool;
}

/// The handle `h` points to, unless it's null or a panic left it unusable.
///
/// # Safety
///
/// `h` is null or points to a live handle that nothing else uses while the borrow lasts.
pub(crate) unsafe fn handle<'a, H: Handle>(h: *mut H) -> Result<&'a mut H, Fail> {
    // SAFETY: the caller promises `h` is null or a live handle used by nothing else while the borrow lasts, so a
    // unique borrow is sound; `as_mut` turns null into `None`.
    let Some(handle) = (unsafe { h.as_mut() }) else {
        return Err(Fail::null(H::NAME));
    };
    if *handle.poisoned() {
        let message = format!("this {} panicked before: free it and make another", H::NAME);
        return Err(Fail::new(SPRIG_ERROR_STATE, message));
    }
    Ok(handle)
}

/// Runs `f` on the handle `h` points to, catching a panic, which leaves the handle unusable.
///
/// # Safety
///
/// `h` is null or points to a live handle that nothing else uses during the call.
unsafe fn run_with<H: Handle, T>(h: *mut H, f: impl FnOnce(&mut H) -> Result<T, Fail>) -> Result<T, SprigStatus> {
    // SAFETY: passed on from the caller, who promises what `handle` needs for the length of the call.
    let handle = unsafe { handle(h) }.map_err(remember)?;
    match catch_unwind(AssertUnwindSafe(|| f(&mut *handle))) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(remember(e)),
        Err(payload) => {
            *handle.poisoned() = true;
            Err(remember_panic(&*payload))
        }
    }
}

/// Runs `f` on the handle `h` points to: what it returns, or `fail` after a failure, a panic (which leaves the
/// handle unusable), or a null or unusable handle.
///
/// # Safety
///
/// `h` is null or points to a live handle that nothing else uses during the call.
pub(crate) unsafe fn with<H: Handle, T>(h: *mut H, fail: T, f: impl FnOnce(&mut H) -> Result<T, Fail>) -> T {
    // SAFETY: passed on from the caller, who promises what `run_with` needs.
    unsafe { run_with(h, f) }.unwrap_or(fail)
}

/// [`with`] for a call that returns a status.
///
/// # Safety
///
/// As [`with`].
pub(crate) unsafe fn with_status<H: Handle>(h: *mut H, f: impl FnOnce(&mut H) -> Result<(), Fail>) -> SprigStatus {
    // SAFETY: passed on from the caller, who promises what `run_with` needs.
    unsafe { run_with(h, f) }.err().unwrap_or(SPRIG_OK)
}

/// Frees a handle made with `Box::into_raw`, catching a panic in its drop. Null does nothing.
///
/// # Safety
///
/// `h` is null or a handle from `Box::into_raw` that nothing uses again.
pub(crate) unsafe fn free<H>(h: *mut H) {
    if h.is_null() {
        return;
    }
    let dropped = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the caller promises `h` came from `Box::into_raw` and isn't used again, so it's owned here.
        drop(unsafe { Box::from_raw(h) });
    }));
    if let Err(payload) = dropped {
        remember_panic(&*payload);
    }
}

/// The UTF-8 string of `len` bytes at `ptr` ([`SPRIG_NUL`]: up to its first NUL byte). A null `ptr` is the empty
/// string when `len` is 0 or [`SPRIG_NUL`].
///
/// # Safety
///
/// `ptr` is null or points to `len` readable bytes (to a NUL byte, for [`SPRIG_NUL`]) that stay unchanged while
/// the string is used.
pub(crate) unsafe fn utf8<'a>(ptr: *const c_char, len: usize, what: &str) -> Result<&'a str, Fail> {
    if ptr.is_null() {
        return if len == 0 || len == SPRIG_NUL {
            Ok("")
        } else {
            Err(Fail::null(what))
        };
    }
    let bytes = if len == SPRIG_NUL {
        // SAFETY: the caller promises a NUL-terminated string at `ptr` for SPRIG_NUL.
        unsafe { CStr::from_ptr(ptr) }.to_bytes()
    } else {
        // SAFETY: the caller promises `len` readable bytes at `ptr`, unchanged while used.
        unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) }
    };
    std::str::from_utf8(bytes).map_err(|e| Fail::new(SPRIG_ERROR_UTF8, format!("{what} isn't UTF-8: {e}")))
}

/// Writes `value` to `out`, unless `out` is null.
///
/// # Safety
///
/// `out` is null or points to a writable `T`.
pub(crate) unsafe fn put<T>(out: *mut T, value: T) {
    // SAFETY: the caller promises `out` is null or writable; `as_mut` turns null into `None`.
    if let Some(out) = unsafe { out.as_mut() } {
        *out = value;
    }
}

/// A Rust string copied into `buffer` with a NUL byte after it, as a [`SprigStr`] valid until `buffer` changes.
pub(crate) fn keep(buffer: &mut String, s: &str) -> SprigStr {
    buffer.clear();
    buffer.push_str(s);
    buffer.push('\0');
    SprigStr::of_terminated(buffer)
}

/// The version of the C API this library has: [`SPRIG_ABI_VERSION`](crate::SPRIG_ABI_VERSION) when it was built.
/// A program compares it with the `SPRIG_ABI_VERSION` of the header it was compiled with, and stops when they
/// differ.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_abi_version() -> u32 {
    crate::SPRIG_ABI_VERSION
}

/// Sprig's version, such as `0.60.0`. Valid for as long as the library is loaded.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_version() -> SprigStr {
    const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "\0");
    SprigStr::of_terminated(VERSION)
}

/// The message of the last call on this thread that failed (empty if none has). Valid until the next call that
/// fails on this thread.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_last_error() -> SprigStr {
    LAST.with(|last| {
        let last = last.borrow();
        if last.1.is_empty() {
            SprigStr::EMPTY
        } else {
            SprigStr::of_terminated(&last.1)
        }
    })
}

/// The status of the last call on this thread that failed ([`SPRIG_OK`] if none has): for calls that return a
/// handle or a value rather than a status.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_last_status() -> SprigStatus {
    LAST.with(|last| last.borrow().0)
}
