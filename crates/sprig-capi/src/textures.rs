//! Engine-owned texture sources for markup images, backgrounds and nine-slice borders.
use crate::document::SprigDocument;
use crate::ffi::{Fail, SprigStatus, SprigStr, with_status};
use crate::immediate_widgets::{slice, string};

/// Associates an image address with an opaque nonzero host texture key and its dimensions. All img/src,
/// background-image/url and border-image references use it, including sprite fragments. SPRIG_ITEM_IMAGE
/// draws name this key: bind its texture in place of the image atlas, draw, then restore the atlas.
/// The texture must be single-sampled 2D, the given dimensions, with premultiplied sRGB-encoded RGBA and a
/// non-sRGB view. The host owns its lifetime, synchronizes writes before draws, and resolves MSAA first.
/// Updating texture contents needs no document update. Resize by replacing the source and binding together.
/// Optional straight-alpha RGBA8 reference pixels are copied for CPU rendering; pass null and zero for
/// transparent CPU output. No GPU readback or atlas upload occurs. Unknown texture keys must be reported by
/// the host backend. This changes the pass-item ABI: recompile backends against the generated header.
/// # Safety
/// `doc` is live and exclusive; src and reference bytes are readable for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_document_set_image_texture(
    doc: *mut SprigDocument,
    src: SprigStr,
    width: u32,
    height: u32,
    texture: u64,
    reference: *const u8,
    reference_len: usize,
) -> SprigStatus {
    // SAFETY: the caller lends the document and readable input views for the duration of this call.
    unsafe {
        with_status(doc, |d| {
            let src = string(src)?;
            // Validate dimensions and key before reading a potentially large reference.
            let mut image =
                sprig::sprig_image::Image::external(width, height, texture).map_err(|e| Fail::range(e.to_string()))?;
            if reference_len != 0 {
                let expected = (width as usize)
                    .checked_mul(height as usize)
                    .and_then(|n| n.checked_mul(4));
                if Some(reference_len) != expected {
                    return Err(Fail::range("reference must contain width * height * 4 bytes"));
                }
                image = sprig::sprig_image::Image::from_rgba8(width, height, slice(reference, reference_len)?.to_vec())
                    .and_then(|i| i.with_texture(texture))
                    .map_err(|e| Fail::range(e.to_string()))?;
            }
            d.doc.set_image(src, std::sync::Arc::new(image));
            Ok(())
        })
    }
}
