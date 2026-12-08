//! Spell checking with Windows' own spell checker (ISpellChecker, Windows 8+), as in the
//! Python version: everything stays on the computer, the languages are those of Windows
//! (Settings › Time & language › Language), and for each text the language with the fewest
//! errors among the chosen ones wins. On other systems there is none: the interface then
//! keeps the WebView's own spell checking.
//!
//! COM objects live on one thread of their own (multithreaded apartment); the commands send
//! it jobs.

use serde::Serialize;

#[derive(Serialize, Clone, Debug, Default)]
pub struct SpellError {
    /// position and length in UTF-16 code units, as JavaScript strings count
    pub start: u32,
    pub len: u32,
    pub word: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Checked {
    /// the language that fits the text best
    pub lang: String,
    pub errors: Vec<SpellError>,
}

#[cfg(windows)]
mod imp {
    use super::{Checked, SpellError};
    use std::collections::HashMap;
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Mutex, OnceLock};
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, ISpellingError, SpellCheckerFactory};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IEnumString, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

    struct State {
        factory: Option<ISpellCheckerFactory>,
        checkers: HashMap<String, ISpellChecker>,
    }

    type Job = Box<dyn FnOnce(&mut State) + Send>;

    fn worker() -> &'static Mutex<Sender<Job>> {
        static TX: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
        TX.get_or_init(|| {
            let (tx, rx) = channel::<Job>();
            std::thread::Builder::new()
                .name("spell".into())
                .spawn(move || {
                    // SAFETY: once, at the start of this thread
                    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    // SAFETY: plain COM creation; failing just means no spell checker
                    let factory: Option<ISpellCheckerFactory> =
                        unsafe { CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }.ok();
                    let mut st = State { factory, checkers: HashMap::new() };
                    while let Ok(job) = rx.recv() {
                        job(&mut st);
                    }
                })
                .expect("spell thread");
            Mutex::new(tx)
        })
    }

    /// Runs `f` on the spell thread and waits for the answer.
    fn run<T: Send + 'static>(f: impl FnOnce(&mut State) -> T + Send + 'static) -> Result<T, String> {
        let (tx, rx) = channel();
        worker()
            .lock()
            .map_err(|e| e.to_string())?
            .send(Box::new(move |st| {
                let _ = tx.send(f(st));
            }))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A string COM handed over: read it and give the memory back.
    fn take(p: PWSTR) -> String {
        if p.is_null() {
            return String::new();
        }
        // SAFETY: a valid NUL-terminated string from COM, freed exactly once here
        unsafe {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        }
    }

    fn strings(e: IEnumString) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            let mut one = [PWSTR::null()];
            let mut got = 0u32;
            // SAFETY: room for one string; `got` says whether it came
            let hr = unsafe { e.Next(&mut one, Some(&mut got as *mut u32)) };
            if hr.is_err() || got == 0 {
                break;
            }
            out.push(take(one[0]));
        }
        out
    }

    fn checker<'a>(st: &'a mut State, lang: &str) -> Option<&'a ISpellChecker> {
        if !st.checkers.contains_key(lang) {
            let f = st.factory.as_ref()?;
            let tag = wide(lang);
            // SAFETY: `tag` lives during the call
            let c = unsafe { f.CreateSpellChecker(PCWSTR(tag.as_ptr())) }.ok()?;
            st.checkers.insert(lang.to_string(), c);
        }
        st.checkers.get(lang)
    }

    fn errors(c: &ISpellChecker, text: &str) -> Vec<SpellError> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let w = wide(text);
        // SAFETY: `w` lives during the call
        let Ok(found) = (unsafe { c.Check(PCWSTR(w.as_ptr())) }) else { return vec![] };
        let mut out = Vec::new();
        loop {
            let mut one: Option<ISpellingError> = None;
            // SAFETY: one out value
            let hr = unsafe { found.Next(&mut one) };
            let Some(err) = one.filter(|_| hr.is_ok()) else { break };
            // SAFETY: plain getters
            let (start, len) = unsafe { (err.StartIndex().unwrap_or(0), err.Length().unwrap_or(0)) };
            let word = units.get(start as usize..(start + len) as usize).map(String::from_utf16_lossy).unwrap_or_default();
            out.push(SpellError { start, len, word });
        }
        out
    }

    pub fn languages() -> Result<Vec<String>, String> {
        run(|st| {
            let Some(f) = st.factory.as_ref() else { return Err("no spell checker".to_string()) };
            // SAFETY: plain getter
            let e = unsafe { f.SupportedLanguages() }.map_err(|e| e.to_string())?;
            Ok(strings(e))
        })?
    }

    pub fn check(text: String, langs: Vec<String>) -> Result<Checked, String> {
        run(move |st| {
            let mut best: Option<Checked> = None;
            for lang in langs {
                let Some(c) = checker(st, &lang) else { continue };
                let errors = errors(c, &text);
                if best.as_ref().map(|b| errors.len() < b.errors.len()).unwrap_or(true) {
                    best = Some(Checked { lang, errors });
                }
            }
            best.unwrap_or_default()
        })
    }

    pub fn suggest(word: String, lang: String) -> Result<Vec<String>, String> {
        run(move |st| {
            let Some(c) = checker(st, &lang) else { return vec![] };
            let w = wide(&word);
            // SAFETY: `w` lives during the call
            match unsafe { c.Suggest(PCWSTR(w.as_ptr())) } {
                Ok(e) => strings(e).into_iter().take(8).collect(),
                Err(_) => vec![],
            }
        })
    }

    /// `ignore`: only for this session; otherwise added to the user's dictionary of Windows.
    pub fn learn(word: String, lang: String, ignore: bool) -> Result<(), String> {
        run(move |st| {
            let Some(c) = checker(st, &lang) else { return Err("no spell checker".to_string()) };
            let w = wide(&word);
            // SAFETY: `w` lives during the call
            unsafe {
                if ignore {
                    c.Ignore(PCWSTR(w.as_ptr()))
                } else {
                    c.Add(PCWSTR(w.as_ptr()))
                }
            }
            .map_err(|e| e.to_string())
        })?
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Checked;
    const NONE: &str = "no spell checker on this system";
    pub fn languages() -> Result<Vec<String>, String> {
        Err(NONE.into())
    }
    pub fn check(_: String, _: Vec<String>) -> Result<Checked, String> {
        Err(NONE.into())
    }
    pub fn suggest(_: String, _: String) -> Result<Vec<String>, String> {
        Err(NONE.into())
    }
    pub fn learn(_: String, _: String, _: bool) -> Result<(), String> {
        Err(NONE.into())
    }
}

pub use imp::{check, languages, learn, suggest};
