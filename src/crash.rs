//! Writes down why a program of BedRock stopped by itself. The file stays on this computer, and
//! quoted text is left out of it, because that could be from a note.

use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread::ThreadId;

const FILE: &str = "crash.txt";
/// Is there from a crash of the app until its next start.
const NEW: &str = "crash-new";
const MOST_BYTES: usize = 20_000;

struct Watched {
    program: &'static str,
    folder: PathBuf,
    main: ThreadId,
}

static WATCHED: OnceLock<Watched> = OnceLock::new();

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("BedRock"))
}

/// The file with the latest crashes, if there were any.
pub fn file() -> Option<PathBuf> {
    folder().map(|folder| folder.join(FILE)).filter(|file| file.is_file())
}

/// Whether the app stopped by itself the last time. Answers only once.
pub fn take_new() -> bool {
    folder().is_some_and(|folder| std::fs::remove_file(folder.join(NEW)).is_ok())
}

/// From here on crashes are written down. Call it first in `main`.
pub fn watch(program: &'static str) {
    let Some(folder) = folder() else { return };
    if WATCHED.set(Watched { program, folder, main: std::thread::current().id() }).is_err() {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        panicked(info);
        before(info);
    }));
    #[cfg(windows)]
    native::watch();
}

fn panicked(info: &PanicHookInfo) {
    let Some(watched) = WATCHED.get() else { return };
    let what = info.payload();
    let what = what.downcast_ref::<&str>().copied().or(what.downcast_ref::<String>().map(String::as_str)).unwrap_or("unknown");
    let place = info.location().map(ToString::to_string).unwrap_or_default();
    // Without its main thread the program ends. Other threads only leave their work undone.
    let is_end = std::thread::current().id() == watched.main;
    write(watched, &format!("{} at {place}", without_quotes(what)), is_end);
}

/// Everything from the first quote to the last one is left out.
fn without_quotes(text: &str) -> String {
    let is_quote = |c: char| matches!(c, '`' | '"');
    let text = match (text.find(is_quote), text.rfind(is_quote)) {
        (Some(from), Some(to)) if from < to => format!("{}…{}", &text[..from], &text[to + 1..]),
        _ => text.to_string(),
    };
    let text = match std::env::var("USERPROFILE") {
        Ok(home) if !home.is_empty() => text.replace(&home, "~"),
        _ => text,
    };
    text.chars().take(300).collect()
}

fn write(watched: &Watched, what: &str, is_end: bool) {
    let time = crate::templates::local_stamp();
    let end = if is_end { "It stopped" } else { "It went on" };
    let entry = format!("{time}  {} {}\n{what}\n{end}.\n\n", watched.program, env!("CARGO_PKG_VERSION"));
    let _ = add(&watched.folder, &entry);
    if is_end && watched.program == "bedrock" {
        let _ = std::fs::write(watched.folder.join(NEW), "");
    }
}

/// The newest entry comes first, and the oldest ones go.
fn add(folder: &Path, entry: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let file = folder.join(FILE);
    let mut text = format!("{entry}{}", std::fs::read_to_string(&file).unwrap_or_default());
    if text.len() > MOST_BYTES {
        let end = text.char_indices().map(|(at, _)| at).take_while(|at| *at <= MOST_BYTES).last().unwrap_or(0);
        let end = text[..end].rfind("\n\n").map_or(end, |at| at + 2);
        text.truncate(end);
    }
    std::fs::write(file, text)
}

/// Crashes Rust does not see, like in a part of Windows or when the stack is full.
#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        next: *const c_void,
        address: usize,
    }

    #[repr(C)]
    struct Pointers {
        record: *const Record,
        context: *const c_void,
    }

    type Filter = unsafe extern "system" fn(*const Pointers) -> i32;
    type Start = unsafe extern "system" fn(*mut c_void) -> u32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetUnhandledExceptionFilter(filter: Filter) -> *mut c_void;
        fn GetModuleHandleW(name: *const u16) -> usize;
        fn CreateThread(security: *const c_void, stack: usize, start: Start, with: *mut c_void, flags: u32, id: *mut u32) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    }

    static CODE: AtomicU32 = AtomicU32::new(0);
    static ADDRESS: AtomicUsize = AtomicUsize::new(0);

    pub fn watch() {
        // SAFETY: the filter lives as long as the program.
        unsafe { SetUnhandledExceptionFilter(crashed) };
    }

    /// The crashed thread may have no stack left or hold a lock, so another one writes, and only
    /// for a short time.
    unsafe extern "system" fn crashed(pointers: *const Pointers) -> i32 {
        const GO_ON: i32 = 0;
        // SAFETY: Windows gives valid pointers for the time of this call.
        unsafe {
            CODE.store((*(*pointers).record).code, Ordering::SeqCst);
            ADDRESS.store((*(*pointers).record).address, Ordering::SeqCst);
            let thread = CreateThread(null(), 0, write, null_mut(), 0, null_mut());
            if !thread.is_null() {
                WaitForSingleObject(thread, 3000);
            }
        }
        GO_ON
    }

    unsafe extern "system" fn write(_with: *mut c_void) -> u32 {
        if let Some(watched) = super::WATCHED.get() {
            let code = CODE.load(Ordering::SeqCst);
            let why = match code {
                0xC000_0005 => " (memory that is not there)",
                0xC000_00FD => " (the stack is full)",
                _ => "",
            };
            // SAFETY: without a name it is this program.
            let start = unsafe { GetModuleHandleW(null()) };
            let place = ADDRESS.load(Ordering::SeqCst).wrapping_sub(start);
            super::write(watched, &format!("Windows error {code:08X}{why} at {place:#x}"), true);
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_from_notes_are_left_out() {
        assert_eq!(without_quotes("index 5 is out of bounds of `my ` secret`"), "index 5 is out of bounds of …");
        assert_eq!(without_quotes("left: \"a\", right: \"b\" end"), "left: … end");
        assert_eq!(without_quotes("plain"), "plain");
    }

    #[test]
    fn the_newest_crash_is_first_and_the_file_stays_small() {
        let dir = tempfile::tempdir().expect("tempdir");
        for number in 0..400 {
            add(dir.path(), &format!("crash {number} ä {}\n\n", "x".repeat(90))).expect("add");
        }
        let text = std::fs::read_to_string(dir.path().join(FILE)).expect("file");
        assert!(text.starts_with("crash 399 ") && text.ends_with("x\n\n") && text.len() <= MOST_BYTES);
    }

    /// Runs this test program again, as one that crashes.
    #[test]
    fn a_crash_is_written_down() {
        const HOW: &str = "BEDROCK_TEST_CRASH";
        fn deep(at: u64) -> u64 {
            let room = std::hint::black_box([at; 512]);
            if at == u64::MAX { 0 } else { deep(at + 1) + room[(at % 512) as usize] }
        }
        if let Ok(how) = std::env::var(HOW) {
            watch("bedrock");
            match how.as_str() {
                "panic" => panic!("broken in `my secret`"),
                "thread" => assert!(std::thread::spawn(|| panic!("small")).join().is_err()),
                "stack" => assert_eq!(deep(1), 0),
                // SAFETY: not safe at all, that is the test.
                _ => unsafe { std::ptr::write_volatile(std::hint::black_box(8 as *mut u8), 1) },
            }
            return;
        }
        for (how, says, is_end) in [("panic", "broken in …", true), ("thread", "small", false), ("stack", "stack is full", true), ("memory", "C0000005", true)] {
            let dir = tempfile::tempdir().expect("tempdir");
            let mut again = std::process::Command::new(std::env::current_exe().expect("program"));
            again.args(["--exact", "crash::tests::a_crash_is_written_down", "--test-threads=1"]);
            again.env(HOW, how).env("LOCALAPPDATA", dir.path()).output().expect("run");
            let folder = dir.path().join("BedRock");
            let text = std::fs::read_to_string(folder.join(FILE)).unwrap_or_default();
            assert!(text.contains(says) && !text.contains("secret"), "{how}: {text}");
            assert_eq!(folder.join(NEW).exists(), is_end, "{how}");
        }
    }
}
