//! Game art: sprites named by `#xywh=` fragments, their regions in mip levels, tints, and a border image cut in
//! nine.

use super::*;
use border_image::{Piece, pieces};
use sprig_style::border_image::{BorderImage, ImageRepeat, ImageWidth, Outset, Slice};

fn image(w: u32, h: u32) -> Arc<sprig_image::Image> {
    Arc::new(sprig_image::Image::from_rgba8(w, h, vec![255; (w * h * 4) as usize]).unwrap())
}

const CTX: LengthCtx = LengthCtx {
    font_size: 16.0,
    line_height: 19.2,
    root_font_size: 16.0,
    root_line_height: 19.2,
    viewport: (100.0, 100.0),
};

#[test]
fn fragments_name_regions_of_an_image() {
    let sheet = image(64, 32);
    let region = |src: &str| Sprite::of(sheet.clone(), src).map(|s| s.region);
    assert_eq!(region("sheet.png"), Some([0, 0, 64, 32]));
    assert_eq!(region("sheet.png#xywh=16,8,16,16"), Some([16, 8, 16, 16]));
    assert_eq!(region("sheet.png#xywh=pixel:16,8,16,16"), Some([16, 8, 16, 16]));
    assert_eq!(region("sheet.png#xywh=percent:50,50,50,50"), Some([32, 16, 32, 16]));
    assert_eq!(region("sheet.png#t=3&xywh=0,0,8,8"), Some([0, 0, 8, 8]));
    // Cut to the image; outside it, nothing.
    assert_eq!(region("sheet.png#xywh=56,24,16,16"), Some([56, 24, 8, 8]));
    assert_eq!(region("sheet.png#xywh=64,0,16,16"), None);
    // A fragment that doesn't parse names all of it.
    for bad in [
        "#xywh=1,2,3",
        "#xywh=1,2,3,4,5",
        "#xywh=-1,0,4,4",
        "#xywh=em:1,1,1,1",
        "#other",
    ] {
        assert_eq!(region(&format!("sheet.png{bad}")), Some([0, 0, 64, 32]), "{bad}");
    }
    // A part of a sprite is in the sprite's coordinates, and cut to it.
    let s = Sprite::of(sheet.clone(), "s#xywh=16,8,16,16").unwrap();
    assert_eq!(s.part([4, 4, 100, 2]).map(|p| p.region), Some([20, 12, 12, 2]));
    assert_eq!(s.part([16, 0, 4, 4]), None);
    // The media look an address up by its file, unless it was loaded under the whole address.
    let mut media = Media::default();
    media.sources.insert("sheet.png".into(), sheet.clone());
    assert_eq!(media.sprite("sheet.png#xywh=0,0,4,4").unwrap().size(), (4, 4));
    assert!(media.sprite("other.png#xywh=0,0,4,4").is_none());
    media.sources.insert("odd#name.png".into(), image(3, 3));
    assert_eq!(media.sprite("odd#name.png").unwrap().size(), (3, 3));
}

#[test]
fn a_region_halves_with_each_level_and_never_empties() {
    let r = cpu::level_region([16, 8, 16, 16], 0, (64, 32));
    assert_eq!(r, ((16, 8), (16, 16)));
    assert_eq!(cpu::level_region([16, 8, 16, 16], 1, (32, 16)), ((8, 4), (8, 8)));
    assert_eq!(cpu::level_region([16, 8, 16, 16], 3, (8, 4)), ((2, 1), (2, 2)));
    // An odd region rounds to the nearest texel, and a tiny one keeps a texel, inside the level.
    assert_eq!(cpu::level_region([3, 0, 1, 1], 2, (16, 8)), ((1, 0), (1, 1)));
    assert_eq!(cpu::level_region([63, 31, 1, 1], 6, (1, 1)), ((0, 0), (1, 1)));
}

#[test]
fn a_tint_multiplies_premultiplied() {
    assert_eq!(cpu::tint_factors([255; 4]), [1.0; 4]);
    let t = cpu::tint_factors([255, 0, 51, 128]);
    let a = 128.0 / 255.0;
    assert_eq!(t, [a, 0.0, 0.2 * a, a]);
}

fn frame(slice: f32, width: [ImageWidth; 4], repeat: [ImageRepeat; 2], fill: bool) -> BorderImage {
    BorderImage {
        source: Some(BgImage::Url("f.png".into())),
        slice: [Slice::Number(slice); 4],
        fill,
        width,
        outset: [Outset::Number(0.0); 4],
        repeat,
    }
}

fn cut(bi: &BorderImage, size: (u32, u32), rect: Rect, border: [f32; 4]) -> Vec<Piece> {
    let mut out = Vec::new();
    pieces(bi, size, rect, border, &CTX, |p| out.push(p));
    out
}

#[test]
fn a_border_image_stretches_its_nine_pieces() {
    let bi = frame(8.0, [ImageWidth::Number(1.0); 4], [ImageRepeat::Stretch; 2], true);
    let p = cut(&bi, (24, 24), Rect::new(10.0, 20.0, 100.0, 60.0), [4.0; 4]);
    assert_eq!(p.len(), 9);
    // Corners: the image's 8 px corners in the box's 4 px ones.
    assert_eq!(p[0].part, [0, 0, 8, 8]);
    assert_eq!(p[0].shape, Rect::new(10.0, 20.0, 4.0, 4.0));
    assert_eq!(p[8].part, [16, 16, 8, 8]);
    assert_eq!(p[8].shape, Rect::new(106.0, 76.0, 4.0, 4.0));
    // The top side stretched along it; the middle filled.
    assert_eq!(p[1].part, [8, 0, 8, 8]);
    assert_eq!(p[1].shape, Rect::new(14.0, 20.0, 92.0, 4.0));
    assert_eq!(p[1].tile.size, [92.0, 4.0]);
    assert_eq!(p[4].shape, Rect::new(14.0, 24.0, 92.0, 52.0));
    assert!(p.iter().all(|p| p.tile.repeat == [false; 2]));
    // Each meets its neighbors edge to edge, so its pixels there aren't antialiased; the outer sides are.
    assert_eq!(p[0].joins, [false, true, true, false]);
    assert_eq!(p[1].joins, [false, true, true, true]);
    assert_eq!(p[4].joins, [true; 4]);
    assert_eq!(p[8].joins, [true, false, false, true]);
    // Without `fill`, no middle, and the sides' inner edges meet nothing.
    let open = frame(8.0, [ImageWidth::Number(1.0); 4], [ImageRepeat::Stretch; 2], false);
    let p = cut(&open, (24, 24), Rect::new(0.0, 0.0, 100.0, 60.0), [4.0; 4]);
    assert_eq!(p.len(), 8);
    assert_eq!(p[1].joins, [false, true, false, true]);
}

#[test]
fn border_image_sides_repeat_round_and_space() {
    let rect = Rect::new(0.0, 0.0, 100.0, 50.0);
    let widths = [ImageWidth::Length(Length::Px(10.0)); 4];
    // Tiles scale with the side: 8 px cut drawn 10 px wide, so 10 px tiles; the 80 px top fits 8.
    let top = |repeat: ImageRepeat| {
        let bi = frame(8.0, widths, [repeat, ImageRepeat::Stretch], false);
        cut(&bi, (24, 24), rect, [0.0; 4])
            .into_iter()
            .filter(|p| p.part == [8, 0, 8, 8])
            .collect::<Vec<_>>()
    };
    let r = top(ImageRepeat::Repeat);
    assert_eq!(r.len(), 1);
    assert_eq!(
        (r[0].tile.origin[0], r[0].tile.size[0], r[0].tile.repeat[0]),
        (45.0, 10.0, true)
    );
    assert_eq!(r[0].shape, Rect::new(10.0, 0.0, 80.0, 10.0));
    // Round: 80 / 10 tiles exactly; with a 75 px side, 7.5 rounds to 8 squeezed ones.
    assert_eq!(top(ImageRepeat::Round)[0].tile.size[0], 10.0);
    let bi = frame(8.0, widths, [ImageRepeat::Round; 2], false);
    let squeezed = cut(&bi, (24, 24), Rect::new(0.0, 0.0, 95.0, 50.0), [0.0; 4]);
    assert_eq!(squeezed[1].tile.size[0], 75.0 / 8.0);
    // Space: whole tiles only, each its own piece, the room left shared out.
    let s = top(ImageRepeat::Space);
    assert_eq!(s.len(), 8);
    assert!(s.iter().all(|p| p.shape.w == 10.0 && !p.tile.repeat[0]));
    let bi = frame(8.0, widths, [ImageRepeat::Space, ImageRepeat::Stretch], false);
    let spaced = cut(&bi, (24, 24), Rect::new(0.0, 0.0, 105.0, 50.0), [0.0; 4]);
    let xs: Vec<f32> = spaced
        .iter()
        .filter(|p| p.part == [8, 0, 8, 8])
        .map(|p| p.shape.x)
        .collect();
    assert_eq!(xs.len(), 8);
    // Spaced tiles meet nothing along the side; the corners meet only the sides down from them.
    assert!(
        spaced
            .iter()
            .filter(|p| p.part == [8, 0, 8, 8])
            .all(|p| p.joins == [false; 4])
    );
    assert_eq!(spaced[0].joins, [false, false, true, false]);
    let gap = 5.0 / 9.0;
    assert!(
        (xs[0] - (10.0 + gap)).abs() < 1e-4 && (xs[1] - xs[0] - (10.0 + gap)).abs() < 1e-4,
        "{xs:?}"
    );
}

#[test]
fn border_image_widths_outsets_and_cuts() {
    // Sides too wide for the box shrink together; a cut past the image is all of it.
    let mut bi = frame(
        8.0,
        [ImageWidth::Length(Length::Px(40.0)); 4],
        [ImageRepeat::Stretch; 2],
        false,
    );
    let p = cut(&bi, (24, 24), Rect::new(0.0, 0.0, 100.0, 50.0), [0.0; 4]);
    assert_eq!(p[0].shape, Rect::new(0.0, 0.0, 25.0, 25.0));
    // `auto` is the cut's size; a percentage is of the area; outsets grow the area.
    bi.width = [
        ImageWidth::Auto,
        ImageWidth::Length(Length::Percent(10.0)),
        ImageWidth::Number(2.0),
        ImageWidth::Auto,
    ];
    bi.outset = [
        Outset::Number(1.0),
        Outset::Length(Length::Px(5.0)),
        Outset::Number(0.0),
        Outset::Number(0.0),
    ];
    let p = cut(&bi, (24, 24), Rect::new(0.0, 10.0, 100.0, 50.0), [3.0; 4]);
    // The area: 3 px up, 5 px right: 105 by 53 from (0, 7).
    assert_eq!(p[0].shape, Rect::new(0.0, 7.0, 8.0, 8.0));
    assert_eq!(p[2].shape, Rect::new(105.0 - 10.5, 7.0, 10.5, 8.0));
    assert_eq!(p[5].shape.h, 6.0);
    bi.slice = [
        Slice::Percent(200.0),
        Slice::Number(0.0),
        Slice::Number(0.0),
        Slice::Number(0.0),
    ];
    let p = cut(&bi, (24, 24), Rect::new(0.0, 10.0, 100.0, 50.0), [3.0; 4]);
    assert!(p.iter().all(|p| p.part[3] == 24), "{p:?}");
    assert_eq!(border_image::outsets(&bi, [3.0; 4], &CTX), [3.0, 5.0, 0.0, 0.0]);
}
