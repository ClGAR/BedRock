//! Windows features BedRock uses without extra crates: opening pictures (GDI+), the file
//! picker, and the Recycle Bin. The DLLs are loaded on first use, so they cost no memory
//! until then.

use std::path::{Path, PathBuf};

/// Decoded picture, cut to fill exactly `width` x `height`. Pixels are premultiplied BGRA.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u32>,
}

/// File types the picker offers and [`load_picture`] understands.
pub const PICTURE_TYPES: [&str; 8] = ["png", "jpg", "jpeg", "bmp", "gif", "tiff", "webp", "svg"];

pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| PICTURE_TYPES.iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

/// Source rectangle `(x, y, width, height)` that fills the target without distortion.
fn cover_crop(source: (u32, u32), target: (u32, u32)) -> (i32, i32, i32, i32) {
    let (sw, sh) = (f64::from(source.0), f64::from(source.1));
    let scale = (f64::from(target.0) / sw).max(f64::from(target.1) / sh);
    let width = (f64::from(target.0) / scale).min(sw);
    let height = (f64::from(target.1) / scale).min(sh);
    (
        ((sw - width) / 2.0) as i32,
        ((sh - height) / 2.0) as i32,
        width.max(1.0) as i32,
        height.max(1.0) as i32,
    )
}

#[cfg(windows)]
pub(super) mod sys {
    use std::ffi::{CString, c_char, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub fn wide(text: &Path) -> Vec<u16> {
        text.as_os_str().encode_wide().chain([0]).collect()
    }

    /// Looks up a function in a Windows DLL.
    ///
    /// # Safety
    /// `F` must be the `extern "system"` function pointer type of `name`.
    pub unsafe fn function<F: Copy>(dll: &str, name: &str) -> Result<F, String> {
        /// Never a file of the same name beside the app.
        const ONLY_FROM_WINDOWS: u32 = 0x800;
        assert_eq!(size_of::<F>(), size_of::<*mut c_void>());
        let missing = || format!("Windows function {name} is not available");
        let symbol = CString::new(name).map_err(|_| missing())?;
        // SAFETY: both strings are null-terminated and outlive the calls. System DLLs are
        // never unloaded, so the returned pointer stays valid.
        let address = unsafe {
            let module = LoadLibraryExW(wide(Path::new(dll)).as_ptr(), std::ptr::null_mut(), ONLY_FROM_WINDOWS);
            if module.is_null() {
                return Err(missing());
            }
            GetProcAddress(module, symbol.as_ptr())
        };
        if address.is_null() {
            return Err(missing());
        }
        // SAFETY: same size (checked above), and the caller vouches for the type.
        Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
    }
}

/// Runs a command of the Windows sound system (MCI) and returns its answer.
#[cfg(windows)]
pub fn sound_command(line: &str) -> Result<String, String> {
    use std::ffi::c_void;
    type Send = unsafe extern "system" fn(*const u16, *mut u16, u32, *mut c_void) -> u32;
    type Explain = unsafe extern "system" fn(u32, *mut u16, u32) -> i32;
    let line = sys::wide(Path::new(line));
    let mut answer = [0_u16; 256];
    let read = |text: &[u16]| {
        let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
        String::from_utf16_lossy(&text[..end])
    };
    // SAFETY: the types follow mciSendStringW and mciGetErrorStringW, the command ends with
    // zero, and the length of the answer is the one of the buffer.
    unsafe {
        let send: Send = sys::function("winmm.dll", "mciSendStringW")?;
        let problem = send(line.as_ptr(), answer.as_mut_ptr(), answer.len() as u32, std::ptr::null_mut());
        if problem != 0 {
            let explain: Explain = sys::function("winmm.dll", "mciGetErrorStringW")?;
            explain(problem, answer.as_mut_ptr(), answer.len() as u32);
            return Err(read(&answer));
        }
    }
    Ok(read(&answer))
}

#[cfg(not(windows))]
pub fn sound_command(_line: &str) -> Result<String, String> {
    Err("sound is only supported on Windows".to_string())
}

/// Lets another BedRock come to the front.
#[cfg(windows)]
pub fn allow_others_in_front() {
    type Allow = unsafe extern "system" fn(u32) -> i32;
    const ANYONE: u32 = u32::MAX;
    // SAFETY: the type follows AllowSetForegroundWindow, which takes no pointers.
    unsafe {
        if let Ok(allow) = sys::function::<Allow>("user32.dll", "AllowSetForegroundWindow") {
            allow(ANYONE);
        }
    }
}

#[cfg(not(windows))]
pub fn allow_others_in_front() {}

/// Lets Windows open `bedrock://` links with this program, for this user only.
#[cfg(windows)]
pub fn register_links() -> Result<(), String> {
    use crate::install::{LINKS, registry};
    let program = std::env::current_exe().map_err(|err| err.to_string())?;
    let open = format!("\"{}\" \"%1\"", program.display());
    let command = format!(r"{LINKS}\shell\open\command");
    let values: [&[&str]; 3] = [&[LINKS, "/ve", "/d", "URL:BedRock"], &[LINKS, "/v", "URL Protocol", "/d", ""], &[&command, "/ve", "/d", &open]];
    values.iter().try_for_each(|value| registry(&[&["add"], *value, &["/f"]].concat()).map(drop))
}

#[cfg(not(windows))]
pub fn register_links() -> Result<(), String> {
    Err("this is only supported on Windows".to_string())
}

/// Opens a picture and scales it to fill `width` x `height`.
pub fn load_picture(path: &Path, width: u32, height: u32) -> Result<Pixels, String> {
    load_picture_sized(path, |_| (width, height))
}

/// Opens a picture and scales it to the size `choose` returns for the size of the file.
#[cfg(windows)]
pub fn load_picture_sized(
    path: &Path,
    choose: impl FnOnce((u32, u32)) -> (u32, u32),
) -> Result<Pixels, String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;
    type Image1 = unsafe extern "system" fn(Handle) -> i32;
    type Size1 = unsafe extern "system" fn(Handle, *mut u32) -> i32;

    #[repr(C)]
    struct StartupInput {
        version: u32,
        debug_callback: *const c_void,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    /// Runs a cleanup function when dropped.
    struct Guard(Image1, Handle);
    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: the handle came from GDI+ and is released exactly once.
            unsafe { (self.0)(self.1) };
        }
    }
    struct Session(unsafe extern "system" fn(usize), usize);
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: token from a successful GdiplusStartup, shut down once, after every
            // `Guard` (they are declared later, so they drop first).
            unsafe { (self.0)(self.1) };
        }
    }

    const PREMULTIPLIED_BGRA: i32 = 0x000E_200B;
    const HIGH_QUALITY: i32 = 7;
    const HALF_PIXEL: i32 = 4;
    const MIRROR: i32 = 3;
    const UNIT_PIXEL: i32 = 2;
    const DLL: &str = "gdiplus.dll";

    const ORIENTATION: u32 = 0x0112;

    #[repr(C)]
    struct Property {
        id: u32,
        length: u32,
        kind: u16,
        value: *const u16,
    }

    // One at a time: a large photo needs a lot of memory while it is opened.
    static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = OPENING.lock();
    // GDI+ is older than this format.
    let has_type = |wanted: &str| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(wanted));
    if has_type("webp") {
        return wic::load(path, choose);
    }
    if has_type("svg") {
        return wic::load_svg(path, choose);
    }
    let check = |code: i32| match code {
        0 => Ok(()),
        _ => Err(format!("could not open {}", path.display())),
    };

    // SAFETY: the function types match the documented GDI+ flat API. Every handle passed on
    // was just returned by GDI+ with a success code, and `data` outlives the bitmap that
    // borrows it because the guards drop at the end of the block.
    unsafe {
        let startup: unsafe extern "system" fn(*mut usize, *const StartupInput, Handle) -> i32 =
            sys::function(DLL, "GdiplusStartup")?;
        let from_file: unsafe extern "system" fn(*const u16, *mut Handle) -> i32 =
            sys::function(DLL, "GdipCreateBitmapFromFile")?;
        let from_memory: unsafe extern "system" fn(i32, i32, i32, i32, *mut u8, *mut Handle) -> i32 =
            sys::function(DLL, "GdipCreateBitmapFromScan0")?;
        let context: unsafe extern "system" fn(Handle, *mut Handle) -> i32 =
            sys::function(DLL, "GdipGetImageGraphicsContext")?;
        let quality: unsafe extern "system" fn(Handle, i32) -> i32 =
            sys::function(DLL, "GdipSetInterpolationMode")?;
        #[allow(clippy::type_complexity)]
        let draw: unsafe extern "system" fn(
            Handle, Handle, i32, i32, i32, i32, i32, i32, i32, i32, i32,
            *const c_void, *const c_void, *const c_void,
        ) -> i32 = sys::function(DLL, "GdipDrawImageRectRectI")?;
        let pixel_offset: unsafe extern "system" fn(Handle, i32) -> i32 =
            sys::function(DLL, "GdipSetPixelOffsetMode")?;
        let new_options: unsafe extern "system" fn(*mut Handle) -> i32 =
            sys::function(DLL, "GdipCreateImageAttributes")?;
        let wrap: unsafe extern "system" fn(Handle, i32, u32, i32) -> i32 =
            sys::function(DLL, "GdipSetImageAttributesWrapMode")?;
        let delete_options: Image1 = sys::function(DLL, "GdipDisposeImageAttributes")?;
        let image_width: Size1 = sys::function(DLL, "GdipGetImageWidth")?;
        let image_height: Size1 = sys::function(DLL, "GdipGetImageHeight")?;
        let dispose: Image1 = sys::function(DLL, "GdipDisposeImage")?;
        let delete_context: Image1 = sys::function(DLL, "GdipDeleteGraphics")?;

        let mut token = 0;
        let input = StartupInput {
            version: 1,
            debug_callback: null(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        check(startup(&mut token, &input, null_mut()))?;
        let _session = Session(sys::function(DLL, "GdiplusShutdown")?, token);

        let mut source = null_mut();
        check(from_file(sys::wide(path).as_ptr(), &mut source))?;
        let _source = Guard(dispose, source);
        // Photos can be stored on their side, with a note how to turn them.
        let property_size: unsafe extern "system" fn(Handle, u32, *mut u32) -> i32 =
            sys::function(DLL, "GdipGetPropertyItemSize")?;
        let property: unsafe extern "system" fn(Handle, u32, u32, *mut Property) -> i32 =
            sys::function(DLL, "GdipGetPropertyItem")?;
        let turn: unsafe extern "system" fn(Handle, i32) -> i32 =
            sys::function(DLL, "GdipImageRotateFlip")?;
        let mut length = 0;
        if property_size(source, ORIENTATION, &mut length) == 0
            && length as usize >= size_of::<Property>() + 2
        {
            // The value lies in the same buffer, right after the struct.
            let mut buffer = vec![0_u64; (length as usize).div_ceil(8)];
            let item = buffer.as_mut_ptr().cast::<Property>();
            if property(source, ORIENTATION, length, item) == 0 && (*item).length >= 2 {
                let turned = match (*item).value.read_unaligned() {
                    2 => 4,
                    3 => 2,
                    4 => 6,
                    5 => 5,
                    6 => 1,
                    7 => 7,
                    8 => 3,
                    _ => 0,
                };
                if turned != 0 {
                    check(turn(source, turned))?;
                }
            }
        }
        let (mut source_width, mut source_height) = (0, 0);
        check(image_width(source, &mut source_width))?;
        check(image_height(source, &mut source_height))?;
        if source_width == 0 || source_height == 0 {
            return Err(format!("{} is empty", path.display()));
        }

        let (width, height) = choose((source_width, source_height));
        if width == 0 || height == 0 {
            return Err("no space for the picture".to_string());
        }
        let mut data = vec![0_u32; width as usize * height as usize];
        {
            let (w, h) = (width as i32, height as i32);
            let mut target = null_mut();
            let memory = data.as_mut_ptr().cast();
            check(from_memory(w, h, w * 4, PREMULTIPLIED_BGRA, memory, &mut target))?;
            let _target = Guard(dispose, target);
            let mut canvas = null_mut();
            check(context(target, &mut canvas))?;
            let _canvas = Guard(delete_context, canvas);
            check(quality(canvas, HIGH_QUALITY))?;
            check(pixel_offset(canvas, HALF_PIXEL))?;
            // Without mirrored borders the outermost pixels would turn see-through.
            let mut options = null_mut();
            check(new_options(&mut options))?;
            let _options = Guard(delete_options, options);
            check(wrap(options, MIRROR, 0, 0))?;
            let (x, y, cw, ch) = cover_crop((source_width, source_height), (width, height));
            check(draw(
                canvas, source, 0, 0, w, h, x, y, cw, ch, UNIT_PIXEL, options, null(), null(),
            ))?;
        }
        Ok(Pixels { width, height, data })
    }
}

#[cfg(not(windows))]
pub fn load_picture_sized(
    _path: &Path,
    _choose: impl FnOnce((u32, u32)) -> (u32, u32),
) -> Result<Pixels, String> {
    Err("pictures are only supported on Windows".to_string())
}

/// Objects of Windows services.
#[cfg(windows)]
pub(super) mod com {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use super::sys;

    #[repr(C)]
    pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

    /// A COM object, released when dropped.
    pub struct Object(pub *mut c_void);
    impl Object {
        /// Function number `index` of the object.
        ///
        /// # Safety
        /// `F` must be the type of that function in the documented interface.
        pub unsafe fn function<F: Copy>(&self, index: usize) -> F {
            // SAFETY: a COM object starts with a pointer to its table of functions.
            unsafe {
                let table = *self.0.cast::<*const *const c_void>();
                std::mem::transmute_copy(&*table.add(index))
            }
        }

        /// Another interface of the same object.
        ///
        /// # Safety
        /// The result must only be used as the interface `kind`.
        pub unsafe fn cast(&self, kind: &Guid) -> Result<Self, String> {
            // SAFETY: function 0 of every COM object is `QueryInterface`.
            unsafe {
                let query: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
                    self.function(0);
                let mut found = null_mut();
                check(query(self.0, kind, &mut found))?;
                Ok(Self(found))
            }
        }
    }
    impl Drop for Object {
        fn drop(&mut self) {
            // SAFETY: function 2 of every COM object is `Release`; the object is owned.
            unsafe {
                let release: unsafe extern "system" fn(*mut c_void) -> u32 = self.function(2);
                release(self.0);
            }
        }
    }

    pub struct Session(unsafe extern "system" fn());
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: matches the successful CoInitializeEx on this thread.
            unsafe { (self.0)() };
        }
    }

    pub fn check(code: i32) -> Result<(), String> {
        if code >= 0 { Ok(()) } else { Err(format!("a Windows service failed ({code:#x})")) }
    }

    /// Starts the use of objects on this thread.
    ///
    /// # Safety
    /// All objects of the thread must be dropped before the session.
    pub unsafe fn session() -> Result<Session, String> {
        // SAFETY: the documented signatures.
        unsafe {
            let start: unsafe extern "system" fn(*const c_void, u32) -> i32 =
                sys::function("ole32.dll", "CoInitializeEx")?;
            let end = sys::function("ole32.dll", "CoUninitialize")?;
            check(start(null(), 0))?;
            Ok(Session(end))
        }
    }

    /// # Safety
    /// The result must only be used as the interface `kind`, in a [`session`].
    pub unsafe fn create(class: &Guid, kind: &Guid) -> Result<Object, String> {
        const IN_PROCESS: u32 = 1;
        // SAFETY: the documented signature.
        unsafe {
            let create: unsafe extern "system" fn(*const Guid, *mut c_void, u32, *const Guid, *mut *mut c_void) -> i32 =
                sys::function("ole32.dll", "CoCreateInstance")?;
            let mut made = null_mut();
            check(create(class, null_mut(), IN_PROCESS, kind, &mut made))?;
            Ok(Object(made))
        }
    }
}

/// The newer picture service of Windows, for formats GDI+ does not know.
#[cfg(windows)]
mod wic {
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use super::com::{self, Guid, Object, check};
    use super::{Pixels, cover_crop, sys};

    const FACTORY: Guid = Guid(0xCACA_F262, 0x9370, 0x4615, [0xA1, 0x3B, 0x9F, 0x55, 0x39, 0xDA, 0x4C, 0x0A]);
    const FACTORY_TYPE: Guid = Guid(0xEC5E_C8A9, 0xC395, 0x4314, [0x9C, 0x77, 0x54, 0xD7, 0xA9, 0x35, 0xFF, 0x70]);
    const PREMULTIPLIED_BGRA: Guid = Guid(0x6FDD_C324, 0x4E03, 0x4BFE, [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x10]);
    const D2D_FACTORY: Guid = Guid(0x0615_2247, 0x6F50, 0x465A, [0x92, 0x45, 0x11, 0x8B, 0xFD, 0x3B, 0x60, 0x07]);
    /// The first version of the drawing service that knows SVG.
    const D2D_CONTEXT: Guid = Guid(0x7836_D248, 0x68CC, 0x4DF6, [0xB9, 0xE8, 0xDE, 0x99, 0x1B, 0xF6, 0x2E, 0xB7]);

    /// Width and height an SVG file asks for.
    fn svg_size(source: &str) -> (f32, f32) {
        let start = source.find("<svg").unwrap_or(0);
        let tag = source[start..].split('>').next().unwrap_or_default();
        let value = |name: &str| {
            let at = tag.find(&format!(" {name}="))? + name.len() + 2;
            let quote = tag[at..].chars().next()?;
            tag[at + 1..].split(quote).next()
        };
        let length = |name| {
            let value = value(name)?.trim().trim_end_matches("px");
            value.parse::<f32>().ok().filter(|length| length.is_finite() && *length > 0.0)
        };
        let view: Vec<f32> = value("viewBox")
            .unwrap_or_default()
            .split([' ', ','])
            .filter_map(|part| part.trim().parse().ok())
            .filter(|number: &f32| number.is_finite())
            .collect();
        let (own_width, own_height) = match view[..] {
            [_, _, width, height] if width > 0.0 && height > 0.0 => (width, height),
            _ => (300.0, 150.0),
        };
        match (length("width"), length("height")) {
            (Some(width), Some(height)) => (width, height),
            (Some(width), None) => (width, width * own_height / own_width),
            (None, Some(height)) => (height * own_width / own_height, height),
            (None, None) => (own_width, own_height),
        }
    }

    /// Draws an SVG file with Direct2D. It shows no text, because the service cannot.
    pub fn load_svg(path: &Path, choose: impl FnOnce((u32, u32)) -> (u32, u32)) -> Result<Pixels, String> {
        type This = *mut c_void;
        #[repr(C)]
        struct Target {
            kind: u32,
            format: u32,
            alpha: u32,
            dpi: [f32; 2],
            usage: u32,
            level: u32,
        }
        #[repr(C)]
        struct Extent(f32, f32);
        const BGRA: u32 = 87;
        const PREMULTIPLIED: u32 = 1;
        const KEEP: u32 = 2;

        let source = std::fs::read(path).map_err(|err| err.to_string())?;
        let natural = svg_size(&String::from_utf8_lossy(&source));
        let whole = |length: f32| length.round().clamp(1.0, 8192.0) as u32;
        let (width, height) = choose((whole(natural.0), whole(natural.1)));
        if width == 0 || height == 0 {
            return Err("no space for the picture".to_string());
        }
        // SAFETY: the function types and numbers follow the documented interfaces, and every
        // object is used only after the call that made it reported success. The objects are
        // released before the session because they are declared later.
        unsafe {
            let _session = com::session()?;
            let factory = com::create(&FACTORY, &FACTORY_TYPE)?;
            let mut made = null_mut();
            let make_bitmap: unsafe extern "system" fn(This, u32, u32, *const Guid, u32, *mut This) -> i32 =
                factory.function(17);
            check(make_bitmap(factory.0, width, height, &PREMULTIPLIED_BGRA, KEEP, &mut made))?;
            let bitmap = Object(made);

            let make_factory: unsafe extern "system" fn(u32, *const Guid, *const c_void, *mut This) -> i32 =
                sys::function("d2d1.dll", "D2D1CreateFactory")?;
            check(make_factory(0, &D2D_FACTORY, null(), &mut made))?;
            let drawing = Object(made);
            let look = Target { kind: 0, format: BGRA, alpha: PREMULTIPLIED, dpi: [96.0; 2], usage: 0, level: 0 };
            let make_target: unsafe extern "system" fn(This, This, *const Target, *mut This) -> i32 =
                drawing.function(13);
            check(make_target(drawing.0, bitmap.0, &look, &mut made))?;
            let target = Object(made);
            let context = target.cast(&D2D_CONTEXT)?;

            let make_stream: unsafe extern "system" fn(*const u8, u32) -> This =
                sys::function("shlwapi.dll", "SHCreateMemStream")?;
            let stream = make_stream(source.as_ptr(), source.len() as u32);
            if stream.is_null() {
                return Err("no memory for the picture".to_string());
            }
            let stream = Object(stream);
            let read: unsafe extern "system" fn(This, This, Extent, *mut This) -> i32 = context.function(115);
            check(read(context.0, stream.0, Extent(natural.0, natural.1), &mut made))?;
            let document = Object(made);

            // Fills the target and cuts what stands over, like for other pictures.
            let scale = (width as f32 / natural.0).max(height as f32 / natural.1);
            let place = |length: u32, natural: f32| (length as f32 - natural * scale) / 2.0;
            let matrix = [scale, 0.0, 0.0, scale, place(width, natural.0), place(height, natural.1)];
            let begin: unsafe extern "system" fn(This) = context.function(48);
            begin(context.0);
            let clear: unsafe extern "system" fn(This, *const f32) = context.function(47);
            clear(context.0, null());
            let transform: unsafe extern "system" fn(This, *const f32) = context.function(30);
            transform(context.0, matrix.as_ptr());
            let draw: unsafe extern "system" fn(This, This) = context.function(116);
            draw(context.0, document.0);
            let end: unsafe extern "system" fn(This, *mut u64, *mut u64) -> i32 = context.function(49);
            check(end(context.0, null_mut(), null_mut()))?;

            let mut data = vec![0_u32; width as usize * height as usize];
            let copy: unsafe extern "system" fn(This, *const [i32; 4], u32, u32, *mut u8) -> i32 =
                bitmap.function(7);
            let bytes = data.len() as u32 * 4;
            check(copy(bitmap.0, null(), width * 4, bytes, data.as_mut_ptr().cast()))?;
            Ok(Pixels { width, height, data })
        }
    }

    pub fn load(path: &Path, choose: impl FnOnce((u32, u32)) -> (u32, u32)) -> Result<Pixels, String> {
        type This = *mut c_void;
        type Make = unsafe extern "system" fn(This, *mut This) -> i32;
        const READ: u32 = 0x8000_0000;
        const SMOOTH: u32 = 3;
        // SAFETY: the function types and numbers follow the documented COM interfaces. Every
        // object is used only after the call that made it reported success, and is released
        // before the session ends because it is declared later.
        unsafe {
            let _session = com::session()?;
            let factory = com::create(&FACTORY, &FACTORY_TYPE)?;
            let mut made = null_mut();

            let open: unsafe extern "system" fn(This, *const u16, *const Guid, u32, u32, *mut This) -> i32 =
                factory.function(3);
            check(open(factory.0, sys::wide(path).as_ptr(), null(), READ, 0, &mut made))?;
            let decoder = Object(made);
            let frame: unsafe extern "system" fn(This, u32, *mut This) -> i32 = decoder.function(13);
            check(frame(decoder.0, 0, &mut made))?;
            let frame = Object(made);

            let make_converter: Make = factory.function(10);
            check(make_converter(factory.0, &mut made))?;
            let converter = Object(made);
            let convert: unsafe extern "system" fn(This, This, *const Guid, u32, This, f64, u32) -> i32 =
                converter.function(8);
            check(convert(converter.0, frame.0, &PREMULTIPLIED_BGRA, 0, null_mut(), 0.0, 0))?;
            let size: unsafe extern "system" fn(This, *mut u32, *mut u32) -> i32 = converter.function(3);
            let mut source = (0, 0);
            check(size(converter.0, &mut source.0, &mut source.1))?;
            let (width, height) = choose(source);
            if source.0 == 0 || source.1 == 0 || width == 0 || height == 0 {
                return Err("no space for the picture".to_string());
            }

            // The whole picture is scaled so that the wanted part has the right size.
            let (x, y, part_width, part_height) = cover_crop(source, (width, height));
            let scale = |length: i32, part: i32, wanted: u32| {
                (f64::from(length) * f64::from(wanted) / f64::from(part)).round() as i32
            };
            let full = (
                scale(source.0 as i32, part_width, width).max(width as i32),
                scale(source.1 as i32, part_height, height).max(height as i32),
            );
            let make_scaler: Make = factory.function(11);
            check(make_scaler(factory.0, &mut made))?;
            let scaler = Object(made);
            let resize: unsafe extern "system" fn(This, This, u32, u32, u32) -> i32 = scaler.function(8);
            check(resize(scaler.0, converter.0, full.0 as u32, full.1 as u32, SMOOTH))?;
            let area = [
                scale(x, part_width, width).min(full.0 - width as i32),
                scale(y, part_height, height).min(full.1 - height as i32),
                width as i32,
                height as i32,
            ];
            let mut data = vec![0_u32; width as usize * height as usize];
            let copy: unsafe extern "system" fn(This, *const [i32; 4], u32, u32, *mut u8) -> i32 =
                scaler.function(7);
            let bytes = data.len() as u32 * 4;
            check(copy(scaler.0, &area, width * 4, bytes, data.as_mut_ptr().cast()))?;
            Ok(Pixels { width, height, data })
        }
    }
}

/// Asks for a picture file. Blocks until the dialog closes, so call it on its own thread.
#[cfg(windows)]
pub fn pick_picture() -> Option<PathBuf> {
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct OpenFileName {
        size: u32,
        owner: *mut c_void,
        instance: *mut c_void,
        filter: *const u16,
        custom_filter: *mut u16,
        max_custom_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_dir: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        file_extension: u16,
        default_extension: *const u16,
        custom_data: isize,
        hook: *const c_void,
        template: *const u16,
        reserved: *mut c_void,
        reserved_flags: u32,
        flags_ex: u32,
    }
    const MUST_EXIST_NO_CHDIR: u32 = 0x0008_1808;

    let patterns = PICTURE_TYPES.map(|ext| format!("*.{ext}")).join(";");
    let filter: Vec<u16> = format!("Pictures\0{patterns}\0\0").encode_utf16().collect();
    let title: Vec<u16> = "Choose a picture\0".encode_utf16().collect();
    let mut file = vec![0_u16; 32_768];
    let mut request = OpenFileName {
        size: size_of::<OpenFileName>() as u32,
        owner: null_mut(),
        instance: null_mut(),
        filter: filter.as_ptr(),
        custom_filter: null_mut(),
        max_custom_filter: 0,
        filter_index: 1,
        file: file.as_mut_ptr(),
        max_file: file.len() as u32,
        file_title: null_mut(),
        max_file_title: 0,
        initial_dir: null(),
        title: title.as_ptr(),
        flags: MUST_EXIST_NO_CHDIR,
        file_offset: 0,
        file_extension: 0,
        default_extension: null(),
        custom_data: 0,
        hook: null(),
        template: null(),
        reserved: null_mut(),
        reserved_flags: 0,
        flags_ex: 0,
    };
    // SAFETY: the struct matches OPENFILENAMEW, and all its buffers outlive the call.
    let is_chosen = unsafe {
        let open: unsafe extern "system" fn(*mut OpenFileName) -> i32 =
            sys::function("comdlg32.dll", "GetOpenFileNameW").ok()?;
        open(&mut request) != 0
    };
    let length = file.iter().position(|&c| c == 0)?;
    (is_chosen && length > 0).then(|| PathBuf::from(OsString::from_wide(&file[..length])))
}

#[cfg(not(windows))]
pub fn pick_picture() -> Option<PathBuf> {
    None
}

/// Asks for a folder. Blocks until the dialog closes, so call it on its own thread.
#[cfg(windows)]
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct BrowseInfo {
        owner: *mut c_void,
        root: *const c_void,
        display_name: *mut u16,
        title: *const u16,
        flags: u32,
        callback: *const c_void,
        data: isize,
        image: i32,
    }
    const REAL_FOLDERS_NEW_DIALOG: u32 = 0x0001 | 0x0040;
    const APARTMENT_THREADED: u32 = 2;

    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut name = [0_u16; 260];
    let mut path = [0_u16; 260];
    let mut request = BrowseInfo {
        owner: null_mut(),
        root: null(),
        display_name: name.as_mut_ptr(),
        title: title.as_ptr(),
        flags: REAL_FOLDERS_NEW_DIALOG,
        callback: null(),
        data: 0,
        image: 0,
    };
    // SAFETY: the struct matches BROWSEINFOW, its buffers have the documented MAX_PATH size and
    // outlive the calls, and the returned list is freed once.
    let is_chosen = unsafe {
        let initialize: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
            sys::function("ole32.dll", "CoInitializeEx").ok()?;
        let free: unsafe extern "system" fn(*mut c_void) = sys::function("ole32.dll", "CoTaskMemFree").ok()?;
        let browse: unsafe extern "system" fn(*mut BrowseInfo) -> *mut c_void =
            sys::function("shell32.dll", "SHBrowseForFolderW").ok()?;
        let path_of: unsafe extern "system" fn(*const c_void, *mut u16) -> i32 =
            sys::function("shell32.dll", "SHGetPathFromIDListW").ok()?;
        // The thread ends after this, and COM with it.
        initialize(null_mut(), APARTMENT_THREADED);
        let chosen = browse(&mut request);
        if chosen.is_null() {
            return None;
        }
        let is_folder = path_of(chosen, path.as_mut_ptr()) != 0;
        free(chosen);
        is_folder
    };
    let length = path.iter().position(|&c| c == 0)?;
    (is_chosen && length > 0).then(|| PathBuf::from(OsString::from_wide(&path[..length])))
}

#[cfg(not(windows))]
pub fn pick_folder(_title: &str) -> Option<PathBuf> {
    None
}

/// The Documents folder, also when OneDrive has moved it.
#[cfg(windows)]
pub fn documents() -> Option<PathBuf> {
    const DOCUMENTS: i32 = 5;
    known_folder(DOCUMENTS)
}

/// Writes a link to a program. An old one with this name is replaced.
#[cfg(windows)]
fn write_shortcut(link: &Path, program: &Path) -> Result<(), String> {
    use std::ffi::c_void;

    use com::{Guid, check};
    type This = *mut c_void;
    type SetText = unsafe extern "system" fn(This, *const u16) -> i32;
    const LAST: [u8; 8] = [0xC0, 0, 0, 0, 0, 0, 0, 0x46];
    const LINK: Guid = Guid(0x0002_1401, 0, 0, LAST);
    const LINK_TYPE: Guid = Guid(0x0002_14F9, 0, 0, LAST);
    const FILE_TYPE: Guid = Guid(0x0000_010B, 0, 0, LAST);

    let about: Vec<u16> = "Your notes and your AI brain\0".encode_utf16().collect();
    let folder = program.parent().unwrap_or(program);
    let (program, folder, place) = (sys::wide(program), sys::wide(folder), sys::wide(link));
    // SAFETY: the function numbers and types follow IShellLinkW and IPersistFile, all texts end
    // with zero and outlive the calls, and the objects are dropped before the session.
    unsafe {
        let _session = com::session()?;
        let link = com::create(&LINK, &LINK_TYPE)?;
        let set = |number: usize, text: &[u16]| check(link.function::<SetText>(number)(link.0, text.as_ptr()));
        set(20, &program)?;
        set(9, &folder)?;
        set(7, &about)?;
        let file = link.cast(&FILE_TYPE)?;
        let save: unsafe extern "system" fn(This, *const u16, i32) -> i32 = file.function(6);
        check(save(file.0, place.as_ptr(), 1))
    }
}

/// In the start menu and on the desktop.
#[cfg(windows)]
fn shortcuts() -> Option<[PathBuf; 2]> {
    const PROGRAMS: i32 = 2;
    const DESKTOP: i32 = 16;
    Some([known_folder(PROGRAMS)?.join("BedRock.lnk"), known_folder(DESKTOP)?.join("BedRock.lnk")])
}

/// Does what the setup file or the list of apps of Windows asks for. False if the app is to open.
#[cfg(windows)]
pub fn set_up() -> bool {
    use crate::install::{self, Ask};
    let word = std::env::args().nth(1).unwrap_or_default();
    let Ok(app) = std::env::current_exe() else {
        return false;
    };
    match word.as_str() {
        install::INSTALLED | install::REGISTER => {
            // BedRock works without them, and Settings can add them later.
            let _ = add_shortcuts();
            let _ = register_links();
            let _ = install::add_entry(&app);
            word == install::REGISTER
        }
        install::UPDATED => {
            let _ = install::add_entry(&app);
            true
        }
        install::UNINSTALL => {
            let is_quiet = std::env::args().any(|arg| arg == "--quiet");
            // Another copy, such as one still being built, is never deleted.
            let Some(folder) = install::folder().filter(|folder| app.parent() == Some(folder)) else {
                return true;
            };
            let question = "Remove BedRock from this computer?\n\nYour notes and settings stay. If you connected an AI, first click Disconnect in Settings, and close all BedRock windows.";
            if is_quiet || install::ask(question, Ask::YesNo) {
                let links = shortcuts().map(Vec::from).unwrap_or_default();
                let (text, kind) = match install::remove(&folder, &app, &links) {
                    Ok(()) => ("BedRock is removed. Your notes are still there.".to_string(), Ask::Ok),
                    Err(problem) => (problem, Ask::Problem),
                };
                if !is_quiet {
                    install::ask(&text, kind);
                }
            }
            true
        }
        _ => {
            // After an update the old program is still there.
            if let Some(folder) = install::folder().filter(|folder| app.parent() == Some(folder)) {
                install::remove_old(&folder);
            }
            false
        }
    }
}

#[cfg(not(windows))]
pub fn set_up() -> bool {
    false
}

#[cfg(windows)]
pub fn add_shortcuts() -> Result<(), String> {
    let program = std::env::current_exe().map_err(|err| err.to_string())?;
    // Windows wants another kind of thread for this than the one of the window.
    let work = std::thread::spawn(move || {
        for link in shortcuts().ok_or("Windows did not say where they are")? {
            write_shortcut(&link, &program)?;
        }
        Ok(())
    });
    work.join().unwrap_or_else(|_| Err("Windows stopped this".to_string()))
}

#[cfg(not(windows))]
pub fn add_shortcuts() -> Result<(), String> {
    Err("this is only supported on Windows".to_string())
}

#[cfg(windows)]
fn known_folder(number: i32) -> Option<PathBuf> {
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::null_mut;
    let mut path = [0_u16; 260];
    // SAFETY: the documented signature, and the buffer has the documented MAX_PATH size.
    let code = unsafe {
        let find: unsafe extern "system" fn(*mut c_void, i32, *mut c_void, u32, *mut u16) -> i32 =
            sys::function("shell32.dll", "SHGetFolderPathW").ok()?;
        find(null_mut(), number, null_mut(), 0, path.as_mut_ptr())
    };
    let length = path.iter().position(|&c| c == 0)?;
    (code == 0 && length > 0).then(|| PathBuf::from(OsString::from_wide(&path[..length])))
}

#[cfg(not(windows))]
pub fn documents() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Documents"))
}

/// Lets the window be moved or resized again after a press that moved nothing.
///
/// `winit` remembers that a move runs until Windows says that it is over. Windows never says so
/// after a quick click, as no move began, and `winit` then ignores every move that follows.
pub fn end_old_drag(id: iced::window::Id) -> iced::Task<super::Message> {
    iced::window::run(id, |window| {
        #[cfg(windows)]
        tell_move_is_over(window);
        #[cfg(not(windows))]
        let _ = window;
    })
    .discard()
}

#[cfg(windows)]
fn tell_move_is_over(window: &dyn iced::window::Window) {
    use iced::window::raw_window_handle::RawWindowHandle;
    use std::ffi::c_void;
    const MOVE_IS_OVER: u32 = 0x0232;
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    // SAFETY: the documented signature; the handle belongs to the open window that is lent here.
    unsafe {
        let send = sys::function::<unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize>("user32.dll", "SendMessageW");
        if let Ok(send) = send {
            send(handle.hwnd.get() as *mut c_void, MOVE_IS_OVER, 0, 0);
        }
    }
}

/// Whether the user lets Windows show animations (Settings, Accessibility, Visual effects).
#[cfg(windows)]
pub fn allows_animation() -> bool {
    use std::ffi::c_void;
    const GET_CLIENT_AREA_ANIMATION: u32 = 0x1042;
    let mut is_on = 1_i32;
    // SAFETY: the documented signature; this query writes one BOOL to `is_on`.
    unsafe {
        let Ok(ask) = sys::function::<unsafe extern "system" fn(u32, u32, *mut c_void, u32) -> i32>(
            "user32.dll",
            "SystemParametersInfoW",
        ) else {
            return true;
        };
        ask(GET_CLIENT_AREA_ANIMATION, 0, (&raw mut is_on).cast(), 0) == 0 || is_on != 0
    }
}

#[cfg(not(windows))]
pub fn allows_animation() -> bool {
    true
}

/// Opens a web or mail address with the program the user chose for it.
///
/// Windows runs whatever it is given here, so only pass addresses from
/// [`super::links::Target::Web`].
#[cfg(windows)]
pub fn open_address(address: &str) -> Result<(), String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    type Open = unsafe extern "system" fn(
        *mut c_void, *const u16, *const u16, *const u16, *const u16, i32,
    ) -> isize;
    const SHOW_NORMAL: i32 = 1;
    let address = sys::wide(Path::new(address));
    // SAFETY: the documented signature; the text is null-terminated and outlives the call.
    let result = unsafe {
        let open: Open = sys::function("shell32.dll", "ShellExecuteW")?;
        open(null_mut(), null(), address.as_ptr(), null(), null(), SHOW_NORMAL)
    };
    // Values up to 32 are errors.
    if result > 32 { Ok(()) } else { Err("no program for this link".to_string()) }
}

#[cfg(not(windows))]
pub fn open_address(address: &str) -> Result<(), String> {
    crate::vault::open_external_path(Path::new(address)).map_err(|err| err.to_string())
}

/// Moves a file to the Recycle Bin.
#[cfg(windows)]
pub fn recycle(path: &Path) -> Result<(), String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct FileOperation {
        window: *mut c_void,
        function: u32,
        from: *const u16,
        to: *const u16,
        flags: u16,
        any_aborted: i32,
        name_mappings: *mut c_void,
        progress_title: *const u16,
    }
    const DELETE: u32 = 3;
    // Allow undo (this is what makes it the Recycle Bin), no prompts, no progress window. Only
    // if something is too large for the Recycle Bin Windows asks before it is lost.
    const TO_RECYCLE_BIN_QUIETLY: u16 = 0x0040 | 0x0010 | 0x0400 | 0x0004 | 0x4000;

    let absolute = std::path::absolute(path).map_err(|err| err.to_string())?;
    let mut from = sys::wide(&absolute);
    from.push(0); // The list of files ends with an empty name.
    let mut request = FileOperation {
        window: null_mut(),
        function: DELETE,
        from: from.as_ptr(),
        to: null(),
        flags: TO_RECYCLE_BIN_QUIETLY,
        any_aborted: 0,
        name_mappings: null_mut(),
        progress_title: null(),
    };
    // SAFETY: the struct matches SHFILEOPSTRUCTW on 64-bit Windows, `from` is a
    // double-null-terminated list that outlives the call.
    let code = unsafe {
        let run: unsafe extern "system" fn(*mut FileOperation) -> i32 =
            sys::function("shell32.dll", "SHFileOperationW")?;
        run(&mut request)
    };
    if code == 0 && request.any_aborted == 0 {
        Ok(())
    } else {
        Err(format!("the Recycle Bin refused the file (code {code})"))
    }
}

#[cfg(not(windows))]
pub fn recycle(_path: &Path) -> Result<(), String> {
    Err("the Recycle Bin is only supported on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_shortcut_is_written_and_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (link, program) = (dir.path().join("BedRock.lnk"), std::env::current_exe().expect("exe"));
        for _ in 0..2 {
            write_shortcut(&link, &program).expect("shortcut");
        }
        let name: Vec<u8> = program.file_name().expect("name").to_string_lossy().encode_utf16().flat_map(u16::to_le_bytes).collect();
        let data = std::fs::read(&link).expect("link");
        assert!(data.windows(name.len()).any(|part| part == name));
    }

    #[test]
    fn cover_crop_keeps_the_aspect_ratio_and_the_middle() {
        assert_eq!(cover_crop((400, 200), (100, 100)), (100, 0, 200, 200));
        assert_eq!(cover_crop((200, 400), (100, 100)), (0, 100, 200, 200));
        assert_eq!(cover_crop((300, 100), (600, 200)), (0, 0, 300, 100));
    }

    #[test]
    fn picture_types_ignore_case() {
        assert!(is_picture(Path::new("a/B.JPG")));
        assert!(is_picture(Path::new("a.webp")) && is_picture(Path::new("a.svg")));
        assert!(!is_picture(Path::new("jpg")));
    }

    /// 2x1 bitmap: red, then blue.
    #[cfg(windows)]
    fn tiny_bmp() -> Vec<u8> {
        let mut bmp = b"BM".to_vec();
        for value in [62_u32, 0, 54, 40, 2, 1] {
            bmp.extend(value.to_le_bytes());
        }
        bmp.extend([1, 0, 24, 0]);
        for value in [0_u32, 8, 0, 0, 0, 0] {
            bmp.extend(value.to_le_bytes());
        }
        bmp.extend([0, 0, 255, 255, 0, 0, 0, 0]);
        bmp
    }

    #[cfg(windows)]
    #[test]
    fn pictures_load_scaled_and_bad_files_fail() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("té st.bmp");
        std::fs::write(&path, tiny_bmp()).expect("write bmp");
        let picture = load_picture(&path, 64, 32).expect("load");
        assert_eq!(picture.data.len(), 64 * 32);
        assert!(picture.data.iter().all(|pixel| pixel >> 24 == 0xFF), "no see-through edges");
        let (left, right) = (picture.data[64 * 16 + 2], picture.data[64 * 16 + 61]);
        assert!((left >> 16) & 0xFF > 200 && left & 0xFF < 60, "{left:08x}");
        assert!(right & 0xFF > 200 && (right >> 16) & 0xFF < 60, "{right:08x}");

        std::fs::write(&path, b"not a picture").expect("write junk");
        assert!(load_picture(&path, 8, 8).is_err());
        assert!(load_picture(&dir.path().join("missing.png"), 8, 8).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn webp_pictures_open_in_the_right_colors() {
        // 16 x 8 pixels, the left half red, the right half blue. Made without loss.
        const FILE: &[u8] = &[82, 73, 70, 70, 38, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 25, 0, 0, 0, 47, 15, 192, 1, 0, 15, 16, 243, 191, 255, 243, 31, 14, 196, 130, 201, 252, 165, 59, 83, 136, 232, 127, 228, 0, 0];
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.webp");
        std::fs::write(&path, FILE).expect("write");
        let picture = load_picture_sized(&path, |size| {
            assert_eq!(size, (16, 8));
            (8, 4)
        })
        .expect("open");
        assert_eq!((picture.width, picture.height, picture.data.len()), (8, 4, 32));
        assert_eq!((picture.data[0], picture.data[31]), (0xFFFF_0000, 0xFF00_00FF));
        std::fs::write(&path, b"no picture").expect("write");
        assert!(load_picture(&path, 8, 4).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn svg_pictures_are_drawn() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.svg");
        let half = r##"<rect width="50" height="100" fill="#ff0000"/></svg>"##;
        for (size, expected) in [
            (r#"viewBox="0 0 100 100""#, (100, 100)),
            (r#"width="20px" height="40" viewBox="0 0 100 200""#, (20, 40)),
            (r#"width="50" viewBox="0 0 100 100""#, (50, 50)),
        ] {
            let source = format!(r#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" {size}>{half}"#);
            std::fs::write(&path, source).expect("write");
            let picture = load_picture_sized(&path, |size| {
                assert_eq!(size, expected);
                (40, if size.1 > size.0 { 80 } else { 40 })
            })
            .expect("draw");
            assert_eq!(picture.data[40 * 10 + 5], 0xFFFF_0000);
            assert_eq!(picture.data[40 * 10 + 35], 0, "nothing is transparent");
        }
        std::fs::write(&path, "no picture").expect("write");
        assert!(load_picture(&path, 8, 8).is_err());
    }
}
