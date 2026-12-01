//! The C interface of NormNorm: a handful of functions over one shared library, for Python's `ctypes` and anything else that
//! can call C. Nothing here panics across the boundary and nothing needs more than the standard library.
//!
//! Text goes in as UTF-8 bytes with a length (no NUL terminator needed) and comes out in a [`Buf`] that the caller gives back
//! with [`nn_buf_free`]. Every function that can fail returns a code: 0 is success.
//!
//! The `normnorm` Python package in `python/` is the intended way in; this file is its contract.

use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};

use normnorm::{Normalizer, Stage};

pub const OK: i32 = 0;
/// The text (or the settings) is not valid UTF-8.
pub const INVALID_UTF8: i32 = 1;
/// A bug: the code panicked. The text is not processed; the caller should use the original.
pub const INTERNAL: i32 = 2;
/// The text is longer than the `max_bytes` setting.
pub const TOO_LONG: i32 = 3;
/// The handle is null.
pub const NO_HANDLE: i32 = 4;

/// A buffer allocated here. Give it back with [`nn_buf_free`] once it has been read.
#[repr(C)]
pub struct Buf {
    pub ptr: *mut u8,
    pub len: usize,
    cap: usize,
}

impl Buf {
    #[cfg(test)]
    const EMPTY: Buf = Buf { ptr: std::ptr::null_mut(), len: 0, cap: 0 };

    fn new(bytes: Vec<u8>) -> Buf {
        let mut bytes = std::mem::ManuallyDrop::new(bytes);
        Buf { ptr: bytes.as_mut_ptr(), len: bytes.len(), cap: bytes.capacity() }
    }
}

/// A normalizer built from settings, with the size limit of this layer.
pub struct Handle {
    normalizer: Normalizer,
    max_bytes: usize,
}

const DEFAULT_MAX_BYTES: usize = 256 * 1024;
static VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (dictionary: OpenCorpora 0.92)\0");

/// The version, a static NUL-terminated string.
#[unsafe(no_mangle)]
pub extern "C" fn nn_version() -> *const c_char {
    VERSION.as_ptr().cast()
}

unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if ptr.is_null() || len == 0 {
        &[]
    } else {
        // SAFETY: the caller guarantees `len` readable bytes at `ptr`
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }
}

fn fail(out: *mut Buf, message: &str) {
    if !out.is_null() {
        // SAFETY: `out` is not null and the caller passed a writable `Buf`
        unsafe { *out = Buf::new(message.as_bytes().to_vec()) };
    }
}

/// Builds a normalizer from `key=value` lines (see `normnorm::SETTINGS`; `max_bytes` is the one key of this layer: the
/// longest text accepted, 262144 by default). Returns null on a mistake in the settings and writes the reason to `err`.
///
/// # Safety
/// `settings` must point to `len` readable bytes; `err` is null or points to a writable [`Buf`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nn_new(settings: *const u8, len: usize, err: *mut Buf) -> *mut Handle {
    // SAFETY: forwarded from the contract of this function
    let raw = unsafe { bytes(settings, len) };
    let built = catch_unwind(AssertUnwindSafe(|| -> Result<Handle, String> {
        let text = std::str::from_utf8(raw).map_err(|e| format!("settings are not UTF-8: {e}"))?;
        let mut max_bytes = DEFAULT_MAX_BYTES;
        let mut rest = String::with_capacity(text.len());
        for line in text.lines() {
            match line.split_once('=') {
                Some((key, value)) if key.trim() == "max_bytes" => {
                    max_bytes = value.trim().parse().map_err(|_| format!("max_bytes: expected a whole number, got {value:?}"))?;
                }
                _ => {
                    rest.push_str(line);
                    rest.push('\n');
                }
            }
        }
        Ok(Handle { normalizer: Normalizer::from_settings(&rest)?, max_bytes })
    }));
    match built {
        Ok(Ok(handle)) => Box::into_raw(Box::new(handle)),
        Ok(Err(message)) => {
            fail(err, &message);
            std::ptr::null_mut()
        }
        Err(_) => {
            fail(err, "internal error while reading the settings");
            std::ptr::null_mut()
        }
    }
}

/// Releases a normalizer. Null is allowed.
///
/// # Safety
/// `handle` comes from [`nn_new`] and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nn_free(handle: *mut Handle) {
    if !handle.is_null() {
        // SAFETY: the pointer was made by Box::into_raw in nn_new
        drop(unsafe { Box::from_raw(handle) });
    }
}

/// Releases a buffer that a function of this library has filled.
///
/// # Safety
/// `buf` was filled by this library and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nn_buf_free(buf: Buf) {
    if !buf.ptr.is_null() {
        // SAFETY: ptr, len and cap are exactly those of the Vec that Buf::new took apart
        drop(unsafe { Vec::from_raw_parts(buf.ptr, buf.len, buf.cap) });
    }
}

/// The pieces of `protect` (strings separated by NUL) as the byte ranges they occupy in `text`.
fn protected(text: &str, protect: &[u8]) -> Vec<std::ops::Range<usize>> {
    let needles: Vec<&str> = protect.split(|&b| b == 0).filter_map(|p| std::str::from_utf8(p).ok()).collect();
    normnorm::find_spans(text, &needles)
}

/// Runs `body` over the text with every failure turned into a code.
fn run(
    handle: *const Handle,
    text: (*const u8, usize),
    protect: (*const u8, usize),
    out: *mut Buf,
    body: fn(&Normalizer, &str, &[u8]) -> Vec<u8>,
) -> i32 {
    if handle.is_null() {
        return NO_HANDLE;
    }
    // SAFETY: the handle is not null and was made by nn_new; the contract says it is alive during the call
    let handle = unsafe { &*handle };
    // SAFETY: forwarded from the contract of the exported functions
    let (text, protect) = unsafe { (bytes(text.0, text.1), bytes(protect.0, protect.1)) };
    if text.len() > handle.max_bytes {
        return TOO_LONG;
    }
    let Ok(text) = std::str::from_utf8(text) else { return INVALID_UTF8 };
    match catch_unwind(AssertUnwindSafe(|| body(&handle.normalizer, text, protect))) {
        Ok(result) => {
            if !out.is_null() {
                // SAFETY: `out` is a writable Buf
                unsafe { *out = Buf::new(result) };
            }
            OK
        }
        Err(_) => INTERNAL,
    }
}

/// The normalized text.
///
/// `protect`: strings separated by NUL that must come out exactly as they are (every occurrence); may be empty.
///
/// # Safety
/// The pointers must be valid for their lengths; `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nn_normalize(
    handle: *const Handle,
    text: *const u8,
    text_len: usize,
    protect: *const u8,
    protect_len: usize,
    out: *mut Buf,
) -> i32 {
    run(handle, (text, text_len), (protect, protect_len), out, |n, text, protect| {
        let spans = protected(text, protect);
        n.normalize_protected(text, &spans).into_owned().into_bytes()
    })
}

/// The whole result as JSON: `text`, `source_text`, `edits`, `issues`, `skipped`, `warnings`.
///
/// # Safety
/// As [`nn_normalize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nn_process(
    handle: *const Handle,
    text: *const u8,
    text_len: usize,
    protect: *const u8,
    protect_len: usize,
    out: *mut Buf,
) -> i32 {
    run(handle, (text, text_len), (protect, protect_len), out, |n, text, protect| {
        let spans = protected(text, protect);
        to_json(&n.process_protected(text, &spans)).into_bytes()
    })
}

/// Where the first complete sentence of the text ends, in **characters**; -1 if none is complete yet, -2 if the text is not
/// UTF-8. For text that arrives piece by piece.
///
/// # Safety
/// `text` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nn_sentence_end(text: *const u8, len: usize) -> i64 {
    // SAFETY: forwarded from the contract of this function
    let Ok(text) = std::str::from_utf8(unsafe { bytes(text, len) }) else { return -2 };
    match catch_unwind(|| normnorm::sentence_end(text).map(|end| text[..end].chars().count() as i64)) {
        Ok(Some(end)) => end,
        Ok(None) => -1,
        Err(_) => -3,
    }
}

fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn json_edits(out: &mut String, edits: &[normnorm::StageEdit]) {
    out.push('[');
    for (k, e) in edits.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        out.push_str("{\"stage\":");
        json_str(
            out,
            match e.stage {
                Stage::Core => "core",
                Stage::Agreement => "agreement",
                Stage::Grammar => "grammar",
                Stage::Orthoepy => "orthoepy",
            },
        );
        out.push_str(",\"rule\":");
        json_str(out, &e.rule_id);
        out.push_str(",\"before\":");
        json_str(out, &e.before);
        out.push_str(",\"after\":");
        json_str(out, &e.after);
        out.push_str(&format!(",\"confidence\":{:.2}}}", e.confidence));
    }
    out.push(']');
}

fn to_json(r: &normnorm::NormResult) -> String {
    let mut out = String::with_capacity(r.text.len() * 2 + 128);
    out.push_str("{\"text\":");
    json_str(&mut out, &r.text);
    out.push_str(",\"source_text\":");
    json_str(&mut out, &r.source_text);
    out.push_str(",\"edits\":");
    json_edits(&mut out, &r.edits);
    out.push_str(",\"skipped\":");
    json_edits(&mut out, &r.skipped);
    out.push_str(",\"issues\":[");
    for (k, i) in r.issues.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        out.push_str("{\"rule\":");
        json_str(&mut out, i.rule_id);
        out.push_str(",\"message\":");
        json_str(&mut out, &i.message);
        out.push_str(",\"suggestion\":");
        match &i.suggestion {
            Some(s) => json_str(&mut out, s),
            None => out.push_str("null"),
        }
        out.push_str(",\"candidates\":[");
        for (j, c) in i.candidates.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            json_str(&mut out, c);
        }
        out.push_str(&format!("],\"confidence\":{:.2}}}", i.confidence));
    }
    out.push_str("],\"warnings\":[");
    for (k, w) in r.warnings.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        out.push_str("{\"message\":");
        json_str(&mut out, &w.message);
        out.push('}');
    }
    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle(settings: &str) -> *mut Handle {
        let mut err = Buf::EMPTY;
        let h = unsafe { nn_new(settings.as_ptr(), settings.len(), &mut err) };
        assert!(!h.is_null(), "{}", unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(err.ptr, err.len)) });
        h
    }

    fn call(
        f: unsafe extern "C" fn(*const Handle, *const u8, usize, *const u8, usize, *mut Buf) -> i32,
        h: *const Handle,
        text: &str,
        protect: &str,
    ) -> (i32, String) {
        let mut out = Buf::EMPTY;
        let code = unsafe { f(h, text.as_ptr(), text.len(), protect.as_ptr(), protect.len(), &mut out) };
        let s = if out.ptr.is_null() {
            String::new()
        } else {
            String::from_utf8(unsafe { std::slice::from_raw_parts(out.ptr, out.len) }.to_vec()).unwrap()
        };
        unsafe { nn_buf_free(out) };
        (code, s)
    }

    #[test]
    fn normalizes_protects_and_reports() {
        let h = handle("skip_markup=true\nagreement=fix");
        assert_eq!(
            call(nn_normalize, h, "Долг 5 руб. по {id}, ЛК 24 часа", "ЛК 24 часа"),
            (OK, "Долг пять рублей по {id}, ЛК 24 часа".to_string())
        );
        let (code, json) = call(nn_process, h, "К директор \"5\"", "");
        assert_eq!(code, OK);
        assert!(json.starts_with("{\"text\":\"К директору \\\"пять\\\"\""), "{json}");
        assert!(json.contains("\"stage\":\"agreement\"") && json.contains("\"rule\":\"cardinal\""), "{json}");
        unsafe { nn_free(h) };
    }

    #[test]
    fn failures_are_codes_not_crashes() {
        let h = handle("max_bytes=20");
        assert_eq!(call(nn_normalize, h, "очень длинный текст, больше двадцати байт", "").0, TOO_LONG);
        let mut out = Buf::EMPTY;
        let bad = [0xffu8, 0xfe];
        assert_eq!(unsafe { nn_normalize(h, bad.as_ptr(), 2, std::ptr::null(), 0, &mut out) }, INVALID_UTF8);
        assert_eq!(unsafe { nn_normalize(std::ptr::null(), b"a".as_ptr(), 1, std::ptr::null(), 0, &mut out) }, NO_HANDLE);
        assert_eq!(call(nn_normalize, h, "", "").1, "");
        unsafe { nn_free(h) };
        unsafe { nn_free(std::ptr::null_mut()) };
    }

    #[test]
    fn mistakes_in_settings_are_reported() {
        let mut err = Buf::EMPTY;
        let s = "agrement=fix";
        assert!(unsafe { nn_new(s.as_ptr(), s.len(), &mut err) }.is_null());
        let message = String::from_utf8(unsafe { std::slice::from_raw_parts(err.ptr, err.len) }.to_vec()).unwrap();
        unsafe { nn_buf_free(err) };
        assert!(message.contains("agreement"), "{message}");
        let s = "max_bytes=many";
        assert!(unsafe { nn_new(s.as_ptr(), s.len(), std::ptr::null_mut()) }.is_null());
    }

    #[test]
    fn sentences_are_counted_in_characters() {
        let text = "Добрый день. По адресу г. Бар";
        assert_eq!(unsafe { nn_sentence_end(text.as_ptr(), text.len()) }, 12);
        let text = "По адресу г. Барнаул";
        assert_eq!(unsafe { nn_sentence_end(text.as_ptr(), text.len()) }, -1);
        assert_eq!(unsafe { nn_sentence_end([0xffu8].as_ptr(), 1) }, -2);
    }

    #[test]
    fn version_is_a_c_string() {
        let v = unsafe { std::ffi::CStr::from_ptr(nn_version()) }.to_str().unwrap();
        assert!(v.starts_with("0.") && v.contains("OpenCorpora"), "{v}");
    }

    #[test]
    fn json_is_escaped() {
        let mut s = String::new();
        json_str(&mut s, "a\"b\\c\n\u{1}ё");
        assert_eq!(s, "\"a\\\"b\\\\c\\n\\u0001ё\"");
    }
}
