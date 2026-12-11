#![allow(unsafe_code)]
use sprig_capi::{document::*, ffi::*, records::*, render::*, textures::*};
use std::ptr;

#[test]
fn engine_image_sources_cross_c_without_uploading_pixels() {
    // SAFETY: all handles are live and exclusive, and all views last through their calls.
    unsafe {
        let doc = sprig_document_from_html(
            c"<body style='margin:0'><img src='engine' style='width:20px;height:20px'></body>".as_ptr(),
            SPRIG_NUL,
        );
        let core = sprig_core_new(1024);
        let src = SprigStr {
            ptr: c"engine".as_ptr(),
            len: SPRIG_NUL,
        };
        let key = 0x1_0000_0001;
        let pixels = [255u8, 0, 0, 255].repeat(4);
        assert_eq!(
            sprig_document_set_image_texture(doc, src, 2, 2, key, pixels.as_ptr(), pixels.len()),
            SPRIG_OK
        );
        assert_eq!(
            sprig_document_set_image_texture(doc, src, 2, 2, 0, ptr::null(), 0),
            SPRIG_ERROR_RANGE
        );
        assert_eq!(
            sprig_document_set_image_texture(doc, src, 2, 2, key, pixels.as_ptr(), 3),
            SPRIG_ERROR_RANGE
        );
        assert_ne!(sprig_document_update(doc, 20, 20, 1.0), SPRIG_DAMAGE_ERROR);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        let mut count = 0;
        let items = sprig_core_pass_items(core, 0, &mut count);
        let items = std::slice::from_raw_parts(items, count);
        let image = items.iter().find(|i| i.kind == SPRIG_ITEM_IMAGE).unwrap();
        assert_eq!(image.texture, key);
        assert_eq!(image.end, image.first + 1);
        let mut cpu = SprigImage {
            width: 0,
            height: 0,
            pixels: ptr::null_mut(),
            len: 0,
        };
        assert_eq!(sprig_document_render_cpu(doc, &mut cpu), SPRIG_OK);
        assert_eq!(std::slice::from_raw_parts(cpu.pixels, cpu.len)[..4], [255, 0, 0, 255]);
        sprig_image_free(&mut cpu);
        // Optional CPU pixels are absent: transparent reference, same host key on the GPU.
        assert_eq!(
            sprig_document_set_image_texture(doc, src, 2, 2, key, ptr::null(), 0),
            SPRIG_OK
        );
        assert_ne!(sprig_document_update(doc, 20, 20, 1.0), SPRIG_DAMAGE_ERROR);
        assert_eq!(sprig_document_render_cpu(doc, &mut cpu), SPRIG_OK);
        assert!(std::slice::from_raw_parts(cpu.pixels, cpu.len).iter().all(|&b| b == 0));
        sprig_image_free(&mut cpu);
        sprig_core_free(core);
        sprig_document_free(doc);
    }
}
