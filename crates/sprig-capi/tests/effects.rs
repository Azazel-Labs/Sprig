//! A C-style custom effect: CSS inputs, animation, CPU/GPU data, lifetime and callback failures.
#![allow(unsafe_code)]
use sprig_capi::{document::*, effect_shapes::*, effects::*, ffi::*, records::*, render::*};
use std::ffi::{CStr, c_void};
use std::ptr;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Default)]
struct Audit {
    paints: AtomicUsize,
    releases: AtomicUsize,
    bad_inputs: AtomicUsize,
}
struct State {
    audit: Arc<Audit>,
    fail: bool,
}
fn s(s: &CStr) -> SprigStr {
    SprigStr {
        ptr: s.as_ptr(),
        len: SPRIG_NUL,
    }
}

unsafe extern "C" fn reach(_: *const SprigEffectValue, _: usize, _: *mut c_void) -> f32 {
    8.0
}
unsafe extern "C" fn paint(fx: *mut SprigFx, frame: *const SprigEffectFrame, data: *mut c_void) -> SprigStatus {
    // SAFETY: registration owns State and supplies the frame/builder for the duration of this call.
    unsafe {
        let state = &*data.cast::<State>();
        let f = &*frame;
        let inputs = std::slice::from_raw_parts(f.inputs, f.input_count);
        state.audit.paints.fetch_add(1, Ordering::Relaxed);
        if inputs.len() != 3 || inputs[0].number != 2.0 || inputs[1].number != 6.0 || inputs[2].color != 0xff332211 {
            state.audit.bad_inputs.fetch_add(1, Ordering::Relaxed);
            return SPRIG_ERROR_RANGE;
        }
        let center = SprigFxPoint {
            x: f.rect.x + 15.0 + f.time as f32 * inputs[0].number,
            y: f.rect.y + 12.0,
        };
        let paint = SprigFxPaint {
            color: inputs[2].color,
            ..Default::default()
        };
        // A deliberate invalid shape must be caught even if the host ignores the status and returns OK.
        let radius = if state.fail { f32::NAN } else { inputs[1].number };
        sprig_fx_disc(fx, center, radius, paint);
        SPRIG_OK
    }
}
unsafe extern "C" fn release(data: *mut c_void) {
    // SAFETY: this is the one final release of the Box transferred to registration.
    let state = unsafe { Box::from_raw(data.cast::<State>()) };
    state.audit.releases.fetch_add(1, Ordering::Relaxed);
}
const PAGE: &CStr = c"<body style='margin:0'><div style='width:80px;height:40px;effect:custom;--custom-speed:2;--custom-radius:6px;--custom-color:#112233'></div><div style='width:80px;height:40px;effect:custom;--custom-speed:2;--custom-radius:6px;--custom-color:#112233'></div></body>";

#[test]
fn typed_inputs_reach_c_callbacks_and_validate_kinds() {
    // SAFETY: strings and callback data live through their calls; the document is used exclusively.
    unsafe {
        let doc = sprig_document_from_html(
            c"<div id='x' style='width:80px;height:40px;effect:custom'></div>".as_ptr(),
            SPRIG_NUL,
        );
        let audit = Arc::new(Audit::default());
        assert_eq!(register(doc, audit.clone(), false), SPRIG_OK);
        let node = sprig_document_element(doc, c"x".as_ptr(), SPRIG_NUL);
        for (param, kind, value) in [
            (
                c"speed",
                SPRIG_EFFECT_NUMBER,
                SprigEffectValue { number: 2.0, color: 0 },
            ),
            (
                c"radius",
                SPRIG_EFFECT_LENGTH,
                SprigEffectValue { number: 6.0, color: 0 },
            ),
            (
                c"color",
                SPRIG_EFFECT_COLOR,
                SprigEffectValue {
                    number: 0.0,
                    color: 0xff332211,
                },
            ),
        ] {
            assert_eq!(
                sprig_document_set_effect_input(doc, node, s(c"custom"), s(param), kind, value),
                SPRIG_OK
            );
        }
        assert_eq!(
            sprig_document_set_effect_input(
                doc,
                node,
                s(c"custom"),
                s(c"radius"),
                SPRIG_EFFECT_NUMBER,
                SprigEffectValue { number: 10.0, color: 0 }
            ),
            SPRIG_ERROR_RANGE
        );
        assert_eq!(
            sprig_document_set_effect_input(
                doc,
                node,
                s(c"custom"),
                s(c"speed"),
                SPRIG_EFFECT_NUMBER,
                SprigEffectValue {
                    number: f32::INFINITY,
                    color: 0
                }
            ),
            SPRIG_ERROR_RANGE
        );
        assert_ne!(sprig_document_update(doc, 100, 60, 1.0), SPRIG_DAMAGE_ERROR);
        let mut image = SprigImage {
            width: 0,
            height: 0,
            pixels: ptr::null_mut(),
            len: 0,
        };
        assert_eq!(sprig_document_render_cpu_over(doc, 0xff000000, &mut image), SPRIG_OK);
        assert!(audit.paints.load(Ordering::Relaxed) > 0);
        assert_eq!(audit.bad_inputs.load(Ordering::Relaxed), 0);
        assert_eq!(
            sprig_document_clear_effect_input(doc, node, s(c"custom"), s(c"speed")),
            SPRIG_OK
        );
        assert_eq!(
            sprig_document_clear_effect_input(doc, node, s(c"custom"), s(c"missing")),
            SPRIG_ERROR_RANGE
        );
        sprig_image_free(&mut image);
        sprig_document_free(doc);
        assert_eq!(audit.releases.load(Ordering::Relaxed), 1);
    }
}

unsafe extern "C" fn additive(fx: *mut SprigFx, _: *const SprigEffectFrame, _: *mut c_void) -> SprigStatus {
    // SAFETY: the host lends this builder during the paint callback.
    unsafe {
        sprig_fx_disc(
            fx,
            SprigFxPoint { x: 10.0, y: 10.0 },
            4.0,
            SprigFxPaint {
                color: 0x80224466,
                additive: true,
                ..Default::default()
            },
        )
    }
}

#[test]
fn cpu_backdrop_is_composed_before_additive_light() {
    // SAFETY: all borrowed strings and outputs live through their calls; no callback retains anything.
    unsafe {
        let doc = sprig_document_from_html(
            c"<body style='margin:0'><div style='width:20px;height:20px;effect:light'></div></body>".as_ptr(),
            SPRIG_NUL,
        );
        assert_eq!(
            sprig_document_register_effect(
                doc,
                s(c"light"),
                ptr::null(),
                0,
                Some(reach),
                Some(additive),
                None,
                ptr::null_mut()
            ),
            SPRIG_OK
        );
        assert_ne!(sprig_document_update(doc, 20, 20, 1.0), SPRIG_DAMAGE_ERROR);
        let mut image = SprigImage {
            width: 0,
            height: 0,
            pixels: ptr::null_mut(),
            len: 0,
        };
        assert_eq!(sprig_document_render_cpu_over(doc, 0xff100000, &mut image), SPRIG_OK);
        let bytes = std::slice::from_raw_parts(image.pixels, image.len);
        assert_eq!(&bytes[..4], &[0, 0, 16, 255]);
        let center = (10 * 20 + 10) * 4;
        assert_eq!(&bytes[center..center + 4], &[51, 34, 33, 255]);
        sprig_image_free(&mut image);
        sprig_document_free(doc);
    }
}

unsafe fn register(doc: *mut SprigDocument, audit: Arc<Audit>, fail: bool) -> SprigStatus {
    let params = [
        SprigEffectParam {
            name: s(c"speed"),
            kind: SPRIG_EFFECT_NUMBER,
            default_value: SprigEffectValue { number: 1.0, color: 0 },
        },
        SprigEffectParam {
            name: s(c"radius"),
            kind: SPRIG_EFFECT_LENGTH,
            default_value: SprigEffectValue { number: 3.0, color: 0 },
        },
        SprigEffectParam {
            name: s(c"color"),
            kind: SPRIG_EFFECT_COLOR,
            default_value: SprigEffectValue {
                number: 0.0,
                color: 0xffffffff,
            },
        },
    ];
    let data = Box::into_raw(Box::new(State { audit, fail })).cast();
    // SAFETY: the document is live, definitions last through registration, callbacks own thread-safe State.
    unsafe {
        sprig_document_register_effect(
            doc,
            s(c"custom"),
            params.as_ptr(),
            params.len(),
            Some(reach),
            Some(paint),
            Some(release),
            data,
        )
    }
}

unsafe fn pixels(doc: *mut SprigDocument) -> Vec<u8> {
    let mut image = SprigImage {
        width: 0,
        height: 0,
        pixels: ptr::null_mut(),
        len: 0,
    };
    // SAFETY: live document and writable image, copied before freeing.
    unsafe {
        assert_eq!(sprig_document_render_cpu(doc, &mut image), SPRIG_OK);
        let pixels = std::slice::from_raw_parts(image.pixels, image.len).to_vec();
        sprig_image_free(&mut image);
        pixels
    }
}
unsafe fn instances(core: *mut SprigCore) -> u32 {
    let mut total = 0;
    // SAFETY: live prepared core; each returned list is consumed before the next call reuses it.
    unsafe {
        for p in 0..sprig_core_pass_count(core) {
            let mut count = 0;
            let items = sprig_core_pass_items(core, p, &mut count);
            for i in 0..count {
                let item = *items.add(i);
                if item.kind == SPRIG_ITEM_EFFECT {
                    let mut place = SprigEffectPlace::default();
                    assert_eq!(sprig_core_effect_place(core, p, item.index, &mut place), SPRIG_OK);
                    if place.visible != 0 {
                        total += place.end - place.first;
                    }
                }
            }
        }
    }
    total
}

#[test]
fn custom_effects_animate_reload_and_release_after_the_last_reference() {
    let audit = Arc::new(Audit::default());
    // SAFETY: all handles are live until freed; callbacks and their shared data satisfy the contract.
    unsafe {
        let old = sprig_document_from_html(PAGE.as_ptr(), SPRIG_NUL);
        assert_eq!(register(old, audit.clone(), false), SPRIG_OK);
        assert_ne!(sprig_document_update(old, 200, 200, 2.0), SPRIG_DAMAGE_ERROR);
        let core = sprig_core_new(1024);
        assert_eq!(sprig_core_update(core, old), SPRIG_OK);
        assert_eq!(instances(core), 2);
        let before = pixels(old);
        assert_eq!(sprig_document_set_time(old, 2.0), SPRIG_OK);
        assert_ne!(sprig_document_update(old, 200, 200, 2.0), SPRIG_DAMAGE_ERROR);
        assert_eq!(sprig_core_update(core, old), SPRIG_OK);
        assert_eq!(instances(core), 2);
        assert_ne!(before, pixels(old), "time updates must repaint custom effects");
        let new = sprig_document_from_html(PAGE.as_ptr(), SPRIG_NUL);
        assert_eq!(sprig_document_keep_state_from(new, old), SPRIG_OK);
        sprig_document_free(old);
        assert_eq!(audit.releases.load(Ordering::Relaxed), 0);
        // Move exclusive use to another thread. Registrations must not tie host callbacks to their creator.
        let address = new as usize;
        std::thread::spawn(move || {
            let doc = address as *mut SprigDocument;
            assert_ne!(sprig_document_update(doc, 200, 200, 2.0), SPRIG_DAMAGE_ERROR);
            assert!(pixels(doc).iter().any(|&v| v != 0));
        })
        .join()
        .unwrap();
        assert!(sprig_document_unregister_effect(new, c"custom".as_ptr(), SPRIG_NUL));
        assert_ne!(sprig_document_update(new, 200, 200, 2.0), SPRIG_DAMAGE_ERROR);
        assert_eq!(sprig_core_update(core, new), SPRIG_OK);
        assert_eq!(instances(core), 0);
        sprig_document_free(new);
        sprig_core_free(core);
        assert_eq!(audit.releases.load(Ordering::Relaxed), 1);
        assert_eq!(audit.bad_inputs.load(Ordering::Relaxed), 0);
        assert!(audit.paints.load(Ordering::Relaxed) >= 4);
    }
}

#[test]
fn callback_errors_do_not_cross_c_and_rejected_registration_keeps_host_ownership() {
    let audit = Arc::new(Audit::default());
    // SAFETY: all arguments remain valid; failed registration does not take ownership of data.
    unsafe {
        let doc = sprig_document_from_html(PAGE.as_ptr(), SPRIG_NUL);
        let state = Box::into_raw(Box::new(State {
            audit: audit.clone(),
            fail: false,
        }));
        assert_eq!(
            sprig_document_register_effect(
                doc,
                s(c"custom"),
                ptr::null(),
                0,
                None,
                Some(paint),
                Some(release),
                state.cast()
            ),
            SPRIG_ERROR_NULL
        );
        assert_eq!(audit.releases.load(Ordering::Relaxed), 0);
        drop(Box::from_raw(state));
        assert_eq!(register(doc, audit.clone(), true), SPRIG_OK);
        // Shape generation happens during CPU rendering or core preparation, not layout.
        assert_ne!(sprig_document_update(doc, 200, 200, 1.0), SPRIG_DAMAGE_ERROR);
        let core = sprig_core_new(1024);
        assert_eq!(sprig_core_update(core, doc), SPRIG_ERROR_PANIC);
        assert_eq!(sprig_core_update(core, doc), SPRIG_ERROR_STATE);
        sprig_core_free(core);
        sprig_document_free(doc);
        assert_eq!(audit.releases.load(Ordering::Relaxed), 1);
    }
}
