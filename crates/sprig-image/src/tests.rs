use super::*;

/// A fixture's bytes, and what Pillow decoded it to (straight RGBA), premultiplied.
fn fixture(name: &str, expected: &str) -> (Vec<u8>, Vec<u8>) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");
    let bytes = std::fs::read(format!("{dir}{name}")).expect("the fixture");
    let mut want = std::fs::read(format!("{dir}{expected}.rgba")).expect("its decoding");
    premultiply(&mut want);
    (bytes, want)
}

/// The first pixel where `got` and `want` differ, and both there.
fn first_difference(got: &[u8], want: &[u8], width: u32) -> Option<(u32, u32, [u8; 4], [u8; 4])> {
    let i = got.chunks(4).zip(want.chunks(4)).position(|(a, b)| a != b)?;
    let px = |s: &[u8]| -> [u8; 4] { s[i * 4..i * 4 + 4].try_into().unwrap() };
    Some((i as u32 % width, i as u32 / width, px(got), px(want)))
}

#[test]
fn every_format_decodes_as_pillow_does() {
    let cases = [
        ("rgba.png", "rgba.png"),
        ("rgb.png", "rgb.png"),
        ("gray.png", "gray.png"),
        ("gray_alpha.png", "gray_alpha.png"),
        ("palette.png", "palette.png"),
        ("gray16.png", "gray16.png"),
        ("rgba.qoi", "rgba.qoi"),
        ("rgb.bmp", "rgb.bmp"),
        ("palette.bmp", "palette.bmp"),
        ("mono.bmp", "mono.bmp"),
        ("rgba.tga", "rgba.tga"),
        ("rgba_rle.tga", "rgba_rle.tga"),
        ("rgb.tga", "rgb.tga"),
        ("gray.tga", "gray.tga"),
        ("palette.tga", "palette.tga"),
        ("rgba.dds", "rgba.dds"),
        ("bc1.dds", "bc1.dds"),
        ("bc2.dds", "bc2.dds"),
        ("bc3.dds", "bc3.dds"),
        ("bc4.dds", "bc4.dds"),
        ("bc5.dds", "bc5.dds"),
        ("bc7.dds", "bc7.dds"),
        ("bc7_cut.dds", "bc7_cut.dds"),
        ("rgba.ktx2", "rgba.png"),
        ("bc7.ktx2", "bc7.dds"),
    ];
    let mut wrong = Vec::new();
    for (name, expected) in cases {
        let (bytes, want) = fixture(name, expected);
        let image = match Image::decode(&bytes) {
            Ok(image) => image,
            Err(e) => {
                wrong.push(format!("{name}: {e}"));
                continue;
            }
        };
        let got = image.rgba(0);
        if got.len() != want.len() {
            wrong.push(format!(
                "{name}: {:?}, {} bytes for {}",
                image.size(),
                got.len(),
                want.len()
            ));
        } else if let Some((x, y, g, w)) = first_difference(got, &want, image.width()) {
            wrong.push(format!("{name}: at {x}, {y} {g:?}, Pillow {w:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn block_images_keep_their_blocks_and_decode_only_what_is_asked_for() {
    let (bytes, _) = fixture("bc7.dds", "bc7.dds");
    let image = Image::decode(&bytes).unwrap();
    assert_eq!(image.format(), Some(Format::Bc7));
    assert_eq!(
        image.blocks_at(0).map(<[u8]>::len),
        Some(Format::Bc7.level_bytes(64, 32))
    );
    assert_eq!(image.blocks_at(1), None, "the file had one level");
    assert!(!image.has_level(0));
    // Level 2 is halved from level 1, halved from level 0.
    assert_eq!(image.level_size(2), (16, 8));
    assert_eq!(image.rgba(2).len(), 16 * 8 * 4);
    assert!(image.has_level(0) && image.has_level(1));
}

#[test]
fn levels_halve_down_to_a_pixel_averaging_premultiplied_colors() {
    // 3 by 1: the odd column is clamped, so the 1 by 1 level averages the first two.
    let image = Image::from_rgba8(3, 1, vec![255, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 255]).unwrap();
    assert_eq!(image.levels(), 2);
    // The clear blue counts for nothing: half the red, half clear.
    assert_eq!(image.rgba(1), &[128, 0, 0, 128]);
    assert_eq!(image.rgba(9), image.rgba(1), "past the last level, the last");
    let big = Image::from_rgba8(100, 40, vec![9; 100 * 40 * 4]).unwrap();
    assert_eq!(big.levels(), 7);
    assert_eq!(big.level_size(6), (1, 1));
    assert_eq!(big.level_for(1.0), 0);
    assert_eq!(big.level_for(1.99), 0);
    assert_eq!(big.level_for(2.0), 1);
    assert_eq!(big.level_for(5.0), 2);
    assert_eq!(big.level_for(1000.0), 6);
    assert_eq!(big.level_for(f32::NAN), 0);
}

#[test]
fn images_are_equal_only_to_themselves() {
    let a = Image::from_rgba8(1, 1, vec![0; 4]).unwrap();
    let b = Image::from_rgba8(1, 1, vec![0; 4]).unwrap();
    assert_eq!(a, a);
    assert_ne!(a, b);
    assert_ne!(a.id(), b.id());
}

#[test]
fn what_is_not_an_image_says_why() {
    assert_eq!(
        Image::decode(&[0xff, 0xd8, 0xff, 0xe0]).unwrap_err(),
        Error::Unsupported("JPEG")
    );
    assert!(matches!(
        Image::decode(b"hello there, not an image"),
        Err(Error::Unsupported(_))
    ));
    let (png, _) = fixture("rgba.png", "rgba.png");
    assert!(Image::decode(&png[..png.len() / 2]).is_err());
    let (dds, _) = fixture("bc1.dds", "bc1.dds");
    assert_eq!(
        Image::decode(&dds[..140]).unwrap_err(),
        Error::Malformed("DDS cut short")
    );
    assert_eq!(Image::from_rgba8(0, 4, Vec::new()).unwrap_err(), Error::Size(0, 4));
    assert!(Image::from_rgba8(2, 2, vec![0; 15]).is_err());
    assert!(Image::from_blocks(8, 8, Format::Bc1, vec![vec![0; 31]], false).is_err());
    // Every cut of every fixture fails or decodes, never panics.
    for name in [
        "rgba.qoi",
        "rgba_rle.tga",
        "palette.bmp",
        "bc7.ktx2",
        "rgba.ktx2",
        "rgba.dds",
    ] {
        let (bytes, _) = fixture(
            name,
            name.replace(".ktx2", ".png").replace("bc7.png", "bc7.dds").as_str(),
        );
        for cut in 0..bytes.len() {
            let _ = Image::decode(&bytes[..cut]);
        }
    }
}
