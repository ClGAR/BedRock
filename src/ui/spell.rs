//! Spelling, checked by the service of Windows with the languages installed there.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use iced::Font;
use iced::advanced::text::Highlighter;
use iced::advanced::text::highlighter::Format;

use super::theme;

enum Question {
    IsWrong(String),
    Suggest(String),
    Learn(String),
}

/// An empty answer means "not wrong" for [`Question::IsWrong`].
type Asked = (Question, Sender<Vec<String>>);

/// The first question starts the service, which takes longer.
const PATIENCE: Duration = Duration::from_millis(400);

fn ask(question: Question) -> Vec<String> {
    static SERVICE: OnceLock<Option<Mutex<Sender<Asked>>>> = OnceLock::new();
    let service = SERVICE.get_or_init(|| {
        let (tx, rx) = channel::<Asked>();
        let thread = std::thread::Builder::new().name("spelling".into());
        // Without the service nothing is wrong and nothing is suggested.
        thread.spawn(move || service::run(rx)).ok().map(|_| Mutex::new(tx))
    });
    let (tx, rx) = channel();
    let sent = service.as_ref().and_then(|service| service.lock().ok()?.send((question, tx)).ok());
    sent.and_then(|()| rx.recv_timeout(PATIENCE).ok()).unwrap_or_default()
}

thread_local! {
    static KNOWN: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
}

pub fn is_wrong(word: &str) -> bool {
    if let Some(known) = KNOWN.with(|known| known.borrow().get(word).copied()) {
        return known;
    }
    let is_wrong = !ask(Question::IsWrong(word.to_string())).is_empty();
    KNOWN.with(|known| {
        let mut known = known.borrow_mut();
        if known.len() > 20_000 {
            known.clear();
        }
        known.insert(word.to_string(), is_wrong);
    });
    is_wrong
}

pub fn suggestions(word: &str) -> Vec<String> {
    let mut found = ask(Question::Suggest(word.to_string()));
    found.truncate(4);
    found
}

/// Adds a word to the dictionary of Windows.
pub fn learn(word: &str) {
    if !cfg!(test) {
        ask(Question::Learn(word.to_string()));
    }
    KNOWN.with(|known| known.borrow_mut().insert(word.to_string(), false));
}

/// The words of a line that are worth checking: no code, links, tags, names in code or
/// abbreviations.
pub fn words(line: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < line.len() {
        let rest = &line[at..];
        let skipped = if rest.starts_with('`') {
            rest[1..].find('`').map(|end| end + 2)
        } else if rest.starts_with("[[") {
            rest.find("]]").map(|end| end + 2)
        } else if rest.starts_with("](") {
            rest.find(')').map(|end| end + 1)
        } else if rest.starts_with(['$', '<']) {
            let end = if rest.starts_with('$') { '$' } else { '>' };
            rest[1..].find(end).map(|end| end + 2)
        } else {
            None
        };
        if let Some(length) = skipped {
            at += length;
            continue;
        }
        let is_part = |c: char| !c.is_whitespace() && !"`[]()<>$*\"“”„,;!?=~|{}".contains(c);
        let length = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
        if length == 0 {
            at += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let part = &rest[..length];
        let trimmed = part.trim_start_matches(['.', ':', '\'', '’', '-', '_', '#', '>']);
        let start = at + part.len() - trimmed.len();
        let word = trimmed.trim_end_matches(['.', ':', '\'', '’', '-', '_', '…', '–', '—']);
        at += length;
        let mut letters = word.chars();
        let is_name = letters.next().is_none() || letters.any(char::is_uppercase);
        let is_plain = word.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '’' | '-'));
        if is_plain && !is_name && word.chars().count() > 1 && !part.starts_with('#') {
            // Parts of `well-known` are words of their own.
            let mut offset = start;
            for piece in word.split('-') {
                if piece.chars().count() > 1 {
                    found.push(offset..offset + piece.len());
                }
                offset += piece.len() + 1;
            }
        }
    }
    found
}

/// The word at a place in a line, if it is spelled wrong.
pub fn wrong_word_at(line: &str, column: usize) -> Option<Range<usize>> {
    let word = words(line).into_iter().find(|word| (word.start..=word.end).contains(&column))?;
    is_wrong(&line[word.clone()]).then_some(word)
}

/// Marks wrong words while a line is edited.
pub struct Marks {
    is_on: bool,
    line: usize,
}

impl Highlighter for Marks {
    type Settings = bool;
    type Highlight = ();
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, ())>;

    fn new(is_on: &bool) -> Self {
        Self { is_on: *is_on, line: 0 }
    }

    fn update(&mut self, is_on: &bool) {
        *self = Self::new(is_on);
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        self.line += 1;
        let mut wrong = Vec::new();
        if self.is_on {
            wrong.extend(words(line).into_iter().filter(|word| is_wrong(&line[word.clone()])).map(|word| (word, ())));
        }
        wrong.into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

pub fn format(_: &(), theme: &iced::Theme) -> Format<Font> {
    Format { color: Some(theme::from_theme(theme).danger), font: None }
}

#[cfg(windows)]
mod service {
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use std::sync::mpsc::Receiver;

    use super::super::platform::{com, sys};
    use super::{Asked, Question};

    type This = *mut c_void;
    type Get = unsafe extern "system" fn(This, *const u16, *mut This) -> i32;

    const FACTORY: com::Guid = com::Guid(0x7AB3_6653, 0x1796, 0x484B, [0xBD, 0xFA, 0xE7, 0x4F, 0x1D, 0xB7, 0xC1, 0xDC]);
    const FACTORY_TYPE: com::Guid =
        com::Guid(0x8E01_8A9D, 0x2415, 0x4677, [0xBF, 0x08, 0x79, 0x4E, 0xA6, 0x1F, 0x94, 0xBB]);

    /// Answers questions until the app ends.
    pub fn run(questions: Receiver<Asked>) {
        // SAFETY: this thread is the only one that uses the objects made here.
        let checkers = unsafe { com::session().and_then(|session| Ok((checkers()?, session))) };
        let checkers = match &checkers {
            Ok((checkers, _)) => checkers.as_slice(),
            Err(_) => &[],
        };
        for (question, answer) in questions {
            // SAFETY: the checkers live as long as the session, on this thread.
            let words = unsafe {
                match &question {
                    // Right in one of the languages is right.
                    Question::IsWrong(word) => {
                        let is_wrong = !checkers.is_empty() && checkers.iter().all(|checker| is_wrong(checker, word));
                        if is_wrong { vec![word.clone()] } else { Vec::new() }
                    }
                    Question::Suggest(word) => {
                        let mut found: Vec<String> = Vec::new();
                        for word in checkers.iter().flat_map(|checker| suggest(checker, word)) {
                            if !found.contains(&word) {
                                found.push(word);
                            }
                        }
                        found
                    }
                    Question::Learn(word) => {
                        for checker in checkers {
                            let add: unsafe extern "system" fn(This, *const u16) -> i32 = checker.function(6);
                            add(checker.0, sys::wide(Path::new(word)).as_ptr());
                        }
                        Vec::new()
                    }
                }
            };
            let _ = answer.send(words);
        }
    }

    /// English, and the languages Windows is used in.
    unsafe fn checkers() -> Result<Vec<com::Object>, String> {
        // SAFETY: the functions have the documented types, and every object is only used
        // after the call that made it reported success.
        unsafe {
            let factory = com::create(&FACTORY, &FACTORY_TYPE)?;
            let mut names = vec!["en-US".to_string()];
            let locale: unsafe extern "system" fn(*mut u16, i32) -> i32 =
                sys::function("kernel32.dll", "GetUserDefaultLocaleName")?;
            let mut name = [0_u16; 85];
            let length = locale(name.as_mut_ptr(), name.len() as i32);
            if length > 1 {
                names.push(String::from_utf16_lossy(&name[..length as usize - 1]));
            }
            names.dedup();
            let is_known: unsafe extern "system" fn(This, *const u16, *mut i32) -> i32 = factory.function(4);
            let create: Get = factory.function(5);
            let mut checkers = Vec::new();
            for name in names {
                let name = sys::wide(Path::new(&name));
                let (mut known, mut made) = (0, null_mut());
                if is_known(factory.0, name.as_ptr(), &mut known) >= 0
                    && known != 0
                    && create(factory.0, name.as_ptr(), &mut made) >= 0
                {
                    checkers.push(com::Object(made));
                }
            }
            Ok(checkers)
        }
    }

    unsafe fn is_wrong(checker: &com::Object, word: &str) -> bool {
        // SAFETY: as documented for ISpellChecker::Check and IEnumSpellingError::Next, which
        // returns S_OK (0) only if there is an error.
        unsafe {
            let check: Get = checker.function(4);
            let mut made = null_mut();
            if check(checker.0, sys::wide(Path::new(word)).as_ptr(), &mut made) < 0 {
                return false;
            }
            let errors = com::Object(made);
            let next: unsafe extern "system" fn(This, *mut This) -> i32 = errors.function(3);
            let mut error = null_mut();
            if next(errors.0, &mut error) != 0 {
                return false;
            }
            drop(com::Object(error));
            true
        }
    }

    unsafe fn suggest(checker: &com::Object, word: &str) -> Vec<String> {
        // SAFETY: as documented for ISpellChecker::Suggest and IEnumString::Next, whose texts
        // are freed with CoTaskMemFree.
        unsafe {
            let suggest: Get = checker.function(5);
            let mut made = null_mut();
            if suggest(checker.0, sys::wide(Path::new(word)).as_ptr(), &mut made) < 0 {
                return Vec::new();
            }
            let list = com::Object(made);
            let next: unsafe extern "system" fn(This, u32, *mut *mut u16, *mut u32) -> i32 = list.function(3);
            let Ok(free) = sys::function::<unsafe extern "system" fn(*const c_void)>("ole32.dll", "CoTaskMemFree") else {
                return Vec::new();
            };
            let mut words = Vec::new();
            let mut text = null_mut();
            while words.len() < 5 && next(list.0, 1, &mut text, null::<u32>().cast_mut()) == 0 && !text.is_null() {
                let length = (0..200).take_while(|&i| *text.add(i) != 0).count();
                words.push(String::from_utf16_lossy(std::slice::from_raw_parts(text, length)));
                free(text.cast());
                text = null_mut();
            }
            words
        }
    }
}

#[cfg(not(windows))]
mod service {
    pub fn run(questions: std::sync::mpsc::Receiver<super::Asked>) {
        for (_, answer) in questions {
            let _ = answer.send(Vec::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_of_the_text_are_checked() {
        let line = "Teh **bold** don’t `codeword` [[Note nam]] [text](adress) well-known GetService API x2 #tagg a_b https://exmple.com café.";
        let found: Vec<&str> = words(line).into_iter().map(|word| &line[word]).collect();
        assert_eq!(found, ["Teh", "bold", "don’t", "text", "well", "known", "café"]);
        for odd in ["", "`", "[[", "$", "](", "é", "--", "<a"] {
            let _ = words(odd);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_finds_mistakes() {
        // A computer without English has nothing to compare with.
        if suggestions("teh").is_empty() {
            return;
        }
        assert!(is_wrong("teh") && !is_wrong("the") && is_wrong("recieve"));
        assert!(suggestions("recieve").contains(&"receive".to_string()));
        assert_eq!(wrong_word_at("a recieve", 5), Some(2..9));
        assert_eq!(wrong_word_at("a receive", 5), None);
        learn("zzqx");
        assert!(!is_wrong("zzqx"));
    }
}
