use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::BTreeMap;

fn le16(b: &[u8], p: usize) -> u16 { u16::from_le_bytes(b[p..p + 2].try_into().unwrap()) }
fn le32(b: &[u8], p: usize) -> usize { u32::from_le_bytes(b[p..p + 4].try_into().unwrap()) as usize }
fn be32(b: &[u8], p: usize) -> usize { u32::from_be_bytes(b[p..p + 4].try_into().unwrap()) as usize }

#[test]
fn icon_assets_agree() {
    let ico = include_bytes!("../assets/app-icon.ico");
    let res = include_bytes!("../assets/app-icon.res");
    assert_eq!(&ico[..6], &[0, 0, 1, 0, 7, 0]);
    let mut resources = BTreeMap::new();
    let mut pos = 0;
    while pos < res.len() {
        let size = le32(res, pos);
        assert_eq!(le32(res, pos + 4), 32);
        assert_eq!(le16(res, pos + 8), 0xffff);
        assert_eq!(le16(res, pos + 12), 0xffff);
        let key = (le16(res, pos + 10), le16(res, pos + 14));
        assert!(resources.insert(key, &res[pos + 32..pos + 32 + size]).is_none());
        pos += 32 + ((size + 3) & !3);
    }
    assert_eq!(pos, res.len());
    assert_eq!(resources.len(), 9);
    assert!(resources[&(0, 0)].is_empty());
    let mut group = ico[..6].to_vec();
    let mut expected_offset = 6 + 16 * 7;
    for (i, dim) in [16usize, 24, 32, 48, 64, 128, 256].into_iter().enumerate() {
        let start = 6 + i * 16;
        assert_eq!(&ico[start..start + 4], &[dim as u8, dim as u8, 0, 0]);
        assert_eq!((le16(ico, start + 4), le16(ico, start + 6)), (1, 32));
        let size = le32(ico, start + 8);
        let offset = le32(ico, start + 12);
        assert_eq!(offset, expected_offset);
        expected_offset += size;
        let data = &ico[offset..offset + size];
        assert_eq!(data, resources[&(3, (i + 1) as u16)]);
        if dim <= 48 {
            assert_eq!((le32(data, 0), le32(data, 4), le32(data, 8)), (40, dim, dim * 2));
            assert_eq!((le16(data, 12), le16(data, 14)), (1, 32));
            assert_eq!(size, 40 + dim * dim * 4 + ((dim + 31) / 32) * 4 * dim);
        } else {
            assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!((be32(data, 16), be32(data, 20)), (dim, dim));
            if dim == 64 { assert_eq!(data, include_bytes!("../assets/app-icon.png")); }
        }
        group.extend(&ico[start..start + 12]);
        group.extend(((i + 1) as u16).to_le_bytes());
    }
    assert_eq!(expected_offset, ico.len());
    assert_eq!(resources[&(14, 1)], group.as_slice());
    let html = include_str!("../assets/template.html");
    let prefix = "<link rel=\"icon\" type=\"image/svg+xml\" href=\"data:image/svg+xml;base64,";
    assert_eq!(html.matches(prefix).count(), 1);
    let encoded = html.split_once(prefix).unwrap().1.split_once("\">").unwrap().0;
    assert_eq!(STANDARD.decode(encoded).unwrap().as_slice(), include_bytes!("../assets/app-icon.svg"));
}

#[cfg(windows)]
#[test]
fn executable_contains_only_selected_bundled_fonts() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_record-archive-tool")).unwrap();
    let contains = |font: &[u8]| exe.windows(font.len()).any(|bytes| bytes == font);
    for (name, font) in [
        ("Hack", epaint_default_fonts::HACK_REGULAR),
        ("Ubuntu-Light", epaint_default_fonts::UBUNTU_LIGHT),
        ("NotoEmoji-Regular", epaint_default_fonts::NOTO_EMOJI_REGULAR),
    ] {
        assert!(contains(font), "missing embedded font: {name}");
    }
    assert!(!contains(epaint_default_fonts::EMOJI_ICON), "emoji-icon-font remains in the executable");
}
