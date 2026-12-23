//! Writes a compiled Windows resource file with the icon, name and version of a program.

const NAME: &str = "BedRock";

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// One resource with its header.
fn add(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    const ENGLISH: u16 = 0x0409;
    pad(out);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32_u32.to_le_bytes());
    for number in [0xFFFF, kind, 0xFFFF, name, 0, 0, 0x1030, ENGLISH, 0, 0, 0, 0] {
        out.extend(number.to_le_bytes());
    }
    out.extend(data);
}

pub fn resources(icon: &[u8], version: &str, file: &str) -> Vec<u8> {
    const PICTURE: u16 = 3;
    const PICTURES: u16 = 14;
    const VERSION: u16 = 16;
    let mut out = Vec::new();
    // Every file of this kind starts with an empty entry.
    add(&mut out, 0, 0, &[]);
    let count = u16::from_le_bytes([icon[4], icon[5]]);
    let mut list = icon[..6].to_vec();
    for number in 1..=count {
        let entry = &icon[6 + 16 * (usize::from(number) - 1)..][..16];
        let part = |at: usize| u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]) as usize;
        add(&mut out, PICTURE, number, &icon[part(12)..][..part(8)]);
        // The list has the number of the picture instead of its place.
        list.extend(&entry[..12]);
        list.extend(number.to_le_bytes());
    }
    add(&mut out, PICTURES, 1, &list);
    add(&mut out, VERSION, 1, &version_info(version, file));
    pad(&mut out);
    out
}

/// A part of the version information: name, value and the parts in it.
fn block(name: &str, is_text: bool, value: &[u8], parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0; 6];
    out.extend(wide(name));
    pad(&mut out);
    out.extend(value);
    for part in parts {
        pad(&mut out);
        out.extend(part);
    }
    let value_size = if is_text { value.len() / 2 } else { value.len() };
    for (at, number) in [out.len(), value_size, usize::from(is_text)].into_iter().enumerate() {
        out[at * 2..at * 2 + 2].copy_from_slice(&(number as u16).to_le_bytes());
    }
    out
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn version_info(version: &str, file: &str) -> Vec<u8> {
    let mut numbers = version.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
    let mut next = || numbers.next().unwrap_or(0);
    let high = next() << 16 | next();
    let low = next() << 16;
    const WINDOWS_NT: u32 = 0x0004_0004;
    let fixed: Vec<u8> = [0xFEEF_04BD, 0x0001_0000, high, low, high, low, 0x3F, 0, WINDOWS_NT, 1, 0, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
    let texts = [("FileDescription", NAME), ("ProductName", NAME), ("InternalName", file), ("OriginalFilename", file), ("FileVersion", version), ("ProductVersion", version)];
    let texts: Vec<Vec<u8>> = texts.iter().map(|(name, value)| block(name, true, &wide(value), &[])).collect();
    // American English, Unicode.
    let texts = block("StringFileInfo", true, &[], &[block("040904b0", true, &[], &texts)]);
    let language: Vec<u8> = [0x0409_u16, 0x04B0].into_iter().flat_map(u16::to_le_bytes).collect();
    let languages = block("VarFileInfo", true, &[], &[block("Translation", false, &language, &[])]);
    block("VS_VERSION_INFO", false, &fixed, &[texts, languages])
}
