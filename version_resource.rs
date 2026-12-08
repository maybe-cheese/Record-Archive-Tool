//! Generate a Win32 VERSIONINFO resource without an additional build dependency.
fn word(out: &mut Vec<u8>, n: u16) { out.extend(n.to_le_bytes()); }
fn dword(out: &mut Vec<u8>, n: u32) { out.extend(n.to_le_bytes()); }
fn utf16(out: &mut Vec<u8>, text: &str) { for n in text.encode_utf16().chain([0]) { word(out, n); } }
fn align(out: &mut Vec<u8>) { while out.len() % 4 != 0 { out.push(0); } }
fn block(key: &str, value: &[u8], value_len: u16, kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    word(&mut out, 0); word(&mut out, value_len); word(&mut out, kind);
    utf16(&mut out, key); align(&mut out); out.extend(value);
    for child in children { align(&mut out); out.extend(child); }
    let len = u16::try_from(out.len()).expect("VERSIONINFO length");
    out[..2].copy_from_slice(&len.to_le_bytes());
    out
}
fn string(key: &str, value: &str) -> Vec<u8> {
    let mut bytes = Vec::new(); utf16(&mut bytes, value);
    block(key, &bytes, (bytes.len() / 2) as u16, 1, &[])
}
pub fn append_version_info(res: &mut Vec<u8>, version: [u16; 3], product_version: &str) {
    let [major, minor, patch] = version;
    let ms = (u32::from(major) << 16) | u32::from(minor);
    let ls = u32::from(patch) << 16;
    let mut fixed = Vec::new();
    // VS_FIXEDFILEINFO: Windows NT, application, no file flags.
    for value in [0xFEEF04BD, 0x00010000, ms, ls, ms, ls, 0x3f, 0, 0x00040004, 1, 0, 0, 0] { dword(&mut fixed, value); }
    let file_version = format!("{major}.{minor}.{patch}.0");
    let strings = [
        string("CompanyName", "MaybeCheese"),
        string("FileDescription", "Record archive tool"),
        string("FileVersion", &file_version),
        string("InternalName", "record-archive-tool"),
        string("LegalCopyright", "Copyright (c) 2026 MaybeCheese"),
        string("OriginalFilename", "record-archive-tool.exe"),
        string("ProductName", "Record archive tool"),
        string("ProductVersion", product_version),
    ];
    let table = block("040904B0", &[], 0, 1, &strings);
    let info = block("StringFileInfo", &[], 0, 1, &[table]);
    let translation = block("Translation", &[0x09, 0x04, 0xB0, 0x04], 4, 0, &[]);
    let vars = block("VarFileInfo", &[], 0, 1, &[translation]);
    let root = block("VS_VERSION_INFO", &fixed, fixed.len() as u16, 0, &[info, vars]);
    // Numeric RT_VERSION (16), resource ID 1, English (US), Unicode.
    align(res);
    dword(res, root.len() as u32); dword(res, 32);
    word(res, 0xffff); word(res, 16); word(res, 0xffff); word(res, 1);
    dword(res, 0); word(res, 0x30); word(res, 0x0409);
    dword(res, 0); dword(res, 0);
    res.extend(root); align(res);
}
