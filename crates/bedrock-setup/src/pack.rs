//! Compression with the library that is part of Windows. A package starts with the size of the
//! file in 8 bytes.

use std::ffi::c_void;
use std::ptr::null_mut;

/// The files of the app. The first one is the app itself.
pub const PROGRAMS: [&str; 3] = ["bedrock.exe", "bedrock-cloud.exe", "bedrock-mcp.exe"];

/// The strongest kind Windows has.
const LZMS: u32 = 5;

type Work = unsafe extern "system" fn(*mut c_void, *const u8, usize, *mut u8, usize, *mut usize) -> i32;

#[link(name = "cabinet")]
unsafe extern "system" {
    fn CreateCompressor(kind: u32, memory: *const c_void, handle: *mut *mut c_void) -> i32;
    fn Compress(handle: *mut c_void, data: *const u8, size: usize, out: *mut u8, room: usize, used: *mut usize) -> i32;
    fn CloseCompressor(handle: *mut c_void) -> i32;
    fn CreateDecompressor(kind: u32, memory: *const c_void, handle: *mut *mut c_void) -> i32;
    fn Decompress(handle: *mut c_void, data: *const u8, size: usize, out: *mut u8, room: usize, used: *mut usize) -> i32;
    fn CloseDecompressor(handle: *mut c_void) -> i32;
}

/// # Safety
/// `work` must follow the signature of `Compress` and take `handle`.
unsafe fn run(work: Work, handle: *mut c_void, data: &[u8], room: usize) -> Option<Vec<u8>> {
    let mut out = vec![0; room];
    let mut used = 0;
    // SAFETY: both sizes are the ones of the buffers.
    let is_done = unsafe { work(handle, data.as_ptr(), data.len(), out.as_mut_ptr(), out.len(), &mut used) };
    out.truncate(used);
    (is_done != 0).then_some(out)
}

#[allow(dead_code, reason = "only used while building")]
pub fn pack(data: &[u8]) -> Option<Vec<u8>> {
    let mut handle = null_mut();
    // SAFETY: the handle is used only after it was made, and closed once.
    let packed = unsafe {
        if CreateCompressor(LZMS, null_mut(), &mut handle) == 0 {
            return None;
        }
        // Data that cannot get smaller needs a little more room than before.
        let packed = run(Compress, handle, data, data.len() + data.len() / 8 + 65_536);
        CloseCompressor(handle);
        packed?
    };
    let mut out = (data.len() as u64).to_le_bytes().to_vec();
    out.extend(packed);
    Some(out)
}

#[allow(dead_code, reason = "not used while building")]
pub fn unpack(package: &[u8]) -> Option<Vec<u8>> {
    let (size, data) = package.split_first_chunk::<8>()?;
    let size = usize::try_from(u64::from_le_bytes(*size)).ok()?;
    let mut handle = null_mut();
    // SAFETY: the handle is used only after it was made, and closed once.
    let file = unsafe {
        if CreateDecompressor(LZMS, null_mut(), &mut handle) == 0 {
            return None;
        }
        let file = run(Decompress, handle, data, size);
        CloseDecompressor(handle);
        file?
    };
    (file.len() == size).then_some(file)
}
