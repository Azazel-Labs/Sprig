//! Big and scaled text, drawn from glyphs' distance fields.

use super::*;
use sprig_text::{FIELD_EM, FIELD_FROM, field_coverage, glyph_field};

/// The font and glyphs of the first glyph run in `list`.
fn first_run(list: &DisplayList) -> (FontId, f32, Vec<GlyphPos>) {
    list.cmds
        .iter()
        .find_map(|c| match c {
            Cmd::Glyphs { font, size, glyphs, .. } => Some((*font, *size, list.glyphs[glyphs.range()].to_vec())),
            _ => None,
        })
        .expect("a glyph run")
}

/// How far a glyph's field is from its mask: the coverage they cover, summed, how much they differ by, summed,
/// and the most they differ by at one pixel.
#[derive(Clone, Copy, Debug, Default)]
struct Off {
    total: f32,
    off: f32,
    worst: f32,
}

/// For each glyph of `text` at `size` px: its id and how far its field is from its mask, at each pixel of the mask
/// and one around it, the glyph's origin at 0, 0.
fn field_vs_mask(text: &str, size: f32) -> Vec<(u32, Off)> {
    let css = format!("{BASE} p {{ margin: 0; font-size: {size}px }}");
    let (list, _, mut engine) = draw_with_engine(&format!("<p>{text}</p>"), &css, 2000.0, size * 1.6);
    let (font, run_size, glyphs) = first_run(&list);
    assert_eq!(run_size, size);
    assert!(size >= FIELD_FROM);
    let k = size / FIELD_EM;
    let mut out = Vec::new();
    for g in &glyphs {
        let mask = cpu::glyph_mask(&mut engine, font, g.glyph, size, 0.0, 0);
        let field = glyph_field(&mut engine, font, g.glyph, 0.0);
        if mask.w == 0 {
            continue;
        }
        assert!(field.w > 0, "glyph {} has a mask but no field", g.glyph);
        let mut o = Off::default();
        for j in -1..mask.h as i32 + 1 {
            for i in -1..mask.w as i32 + 1 {
                let (x, y) = (mask.x + i, mask.y + j);
                let want = if i < 0 || j < 0 || i >= mask.w as i32 || j >= mask.h as i32 {
                    0.0
                } else {
                    mask.cov[j as usize * mask.w + i as usize]
                };
                let u = (x as f32 + 0.5 - field.x as f32 * k) / k - 0.5;
                let v = (y as f32 + 0.5 - field.y as f32 * k) / k - 0.5;
                let d = (field_coverage(field.sample(u, v), k) - want).abs();
                o.total += want;
                o.off += d;
                o.worst = o.worst.max(d);
            }
        }
        out.push((g.glyph, o));
    }
    out
}

#[test]
fn big_glyphs_from_fields_cover_what_their_masks_do() {
    let glyphs = field_vs_mask("Hag&amp;8@", 96.0);
    let total: f32 = glyphs.iter().map(|(_, o)| o.total).sum();
    let off: f32 = glyphs.iter().map(|(_, o)| o.off).sum();
    let worst = glyphs.iter().map(|(_, o)| o.worst).fold(0.0, f32::max);
    assert!(total > 1000.0, "the glyphs cover {total} pixels");
    // Edges are smooth either way; the field rounds corners a little, which a pixel's coverage barely shows.
    assert!(off / total < 0.02, "off by {off} of {total} pixels' coverage");
    assert!(worst < 0.5, "a pixel off by {worst}");
}

/// Glyphs whose strokes overlap (A's apex, the notch of M, W's crossing strokes, $'s bar): their fields are made
/// from the outline of what they fill, or the crossings show specks and holes.
#[test]
fn overlapping_strokes_leave_no_holes_in_fields() {
    for (glyph, o) in field_vs_mask("AMVWwk&amp;@$%", 160.0) {
        // & keeps a faint speck (about 0.6 at three pixels) where its strokes cross at a shallow angle.
        assert!(o.worst < 0.7, "glyph {glyph}: a pixel off by {}", o.worst);
        assert!(o.off / o.total < 0.02, "glyph {glyph}: off by {} of {}", o.off, o.total);
    }
}

#[test]
fn big_text_draws_from_fields_and_small_text_from_masks() {
    let css = format!("{BASE} p {{ margin: 0; font-size: 96px; color: #000 }} b {{ font-size: 16px }}");
    let (list, img, mut engine) = draw_with_engine("<p>H<b>H</b></p>", &css, 200.0, 140.0);
    let mut r = cpu::Renderer::new();
    r.set_backdrop(Color::WHITE);
    r.render(&list, &mut engine, None);
    assert!(!r.raster.fields.is_empty(), "the big H's field");
    assert!(!r.raster.glyphs.is_empty(), "the small H's mask");
    // The big H's stem is solid black, and the page around it white.
    let dark = img.pixels.chunks(4).filter(|p| p[0] < 10).count();
    assert!(dark > 500, "{dark} dark pixels");
}
