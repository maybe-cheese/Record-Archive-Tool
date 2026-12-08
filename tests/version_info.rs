#[path = "../version_resource.rs"]
mod version_resource;

#[test]
fn version_resource_preserves_icon_and_contains_version() {
    let icon = include_bytes!("../assets/app-icon.res");
    let mut bytes = icon.to_vec();
    version_resource::append_version_info(&mut bytes, [1, 2, 3], "1.2.3");
    assert_eq!(&bytes[..icon.len()], icon);
    let p = (icon.len() + 3) & !3;
    let header = &bytes[p..p+32];
    assert_eq!(&header[4..16], &[32,0,0,0,255,255,16,0,255,255,1,0]);
    let len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    let data = &bytes[p+32..p+32+len];
    assert_eq!(u16::from_le_bytes(data[..2].try_into().unwrap()) as usize, len);
    assert_eq!(&data[40..56], &[0xbd,0x04,0xef,0xfe,0,0,1,0,2,0,1,0,0,0,3,0]);
    for text in ["MaybeCheese", "Record archive tool", "1.2.3.0", "1.2.3"] {
        let needle: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        assert!(data.windows(needle.len()).any(|w| w == needle));
    }
}
