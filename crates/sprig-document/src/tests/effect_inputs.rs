use super::*;
use sprig_fx::effect::{Effect, Frame as FxFrame, Inputs, Param, Value};
use sprig_style::values::Color;

struct Dot;
impl Effect for Dot {
    fn params(&self) -> Vec<Param> {
        vec![
            Param::number("brightness", 1.0),
            Param::length("radius", 4.0),
            Param::color("color", Color::WHITE),
        ]
    }
    fn reach(&self, i: &Inputs<'_>) -> f32 {
        i.number("radius")
    }
    fn paint(&self, fx: &mut sprig_fx::Fx, f: &FxFrame<'_>) {
        let mut c = f.inputs.color("color");
        c.a *= f.inputs.number("brightness");
        fx.disc(
            [f.shape.rect.x, f.shape.rect.y],
            f.inputs.number("radius"),
            &sprig_fx::Fill::new(c),
        );
    }
}
const PAGE: &str = "<style>#a {width:40px;height:20px;margin:30px;effect:dot;--dot-color:red;transition:--dot-radius 1s linear} #a.on {--dot-radius:20px}</style><body style='background:black'><div id='a'></div><div id='b' style='effect:dot'></div></body>";

#[test]
fn typed_effect_reach_can_bring_a_culled_element_into_view() {
    let mut doc = Document::from_html(
        "reach",
        "<body style='margin:0;background:black'><div style='width:100px;height:40px;overflow:hidden'><div id='off' style='margin-top:100px;width:20px;height:20px;effect:dot'></div></div></body>",
    );
    doc.register_effect("dot", Dot);
    step(&mut doc, |_| {});
    let node = doc.element_by_id("off").unwrap();
    let before = doc.current().unwrap().clone();
    let before = doc.render(&before, 1.0);
    step(&mut doc, |d| {
        d.set_effect_input(node, "dot", "radius", Some(Value::Number(120.0)))
            .unwrap();
    });
    let after = doc.current().unwrap().clone();
    assert_ne!(before, doc.render(&after, 1.0));
    step(&mut doc, |d| {
        d.set_effect_input(node, "dot", "radius", None).unwrap();
    });
    let reset = doc.current().unwrap().clone();
    assert_eq!(before, doc.render(&reset, 1.0));
}

#[test]
fn typed_effect_inputs_override_css_and_repaint_their_reach() {
    let mut doc = Document::from_html("inputs", PAGE);
    doc.register_effect("dot", Dot);
    step(&mut doc, |_| {});
    let a = doc.element_by_id("a").unwrap();
    let b = doc.element_by_id("b").unwrap();
    let value = |d: &Document, n, p: &str| {
        d.current()
            .unwrap()
            .display_list
            .cmds
            .iter()
            .find_map(|cmd| match cmd {
                Cmd::Effect { node, call, .. } if *node == n => call.with_inputs_at(d.time(), |i| i.get(p)),
                _ => None,
            })
            .unwrap()
    };
    step(&mut doc, |d| {
        d.set_class(a, "on", true);
    });
    doc.set_time(0.5);
    step(&mut doc, |_| {});
    assert_eq!(value(&doc, a, "radius"), Value::Number(12.0));
    let mut cpu = sprig_paint::cpu::Renderer::new();
    let before = doc.current().unwrap().clone();
    cpu.render(&before.display_list, doc.engine_mut(), None);
    for radius in [30.0, 2.0, 16.0] {
        let damage = step(&mut doc, |d| {
            assert!(
                d.set_effect_input(a, "dot", "radius", Some(Value::Number(radius)))
                    .unwrap()
            );
            assert!(
                d.set_effect_input(a, "dot", "color", Some(Value::Color(Color::from_hex(0x0088ff))))
                    .is_ok()
            );
            // A CSS color edit at the same time must not hide the effect's repaint behind a recolor.
            d.set_attr(a, "style", Some(&format!("color:rgb({} 0 0)", radius as u8)));
        });
        assert_eq!(value(&doc, a, "radius"), Value::Number(radius));
        assert_eq!(value(&doc, b, "radius"), Value::Number(4.0));
        let frame = doc.current().unwrap().clone();
        let ranges = match &damage {
            Damage::Paint(r) => Some(r.as_slice()),
            Damage::None => Some(&[][..]),
            _ => None,
        };
        let actual = cpu.render(&frame.display_list, doc.engine_mut(), ranges).clone();
        assert_eq!(actual, doc.render(&frame, 1.0));
        assert_eq!(
            step(&mut doc, |d| {
                assert!(
                    !d.set_effect_input(a, "dot", "radius", Some(Value::Number(radius)))
                        .unwrap()
                );
            }),
            Damage::None
        );
    }
    step(&mut doc, |d| {
        d.set_effect_input(a, "dot", "radius", None).unwrap();
    });
    assert_eq!(value(&doc, a, "radius"), Value::Number(12.0));
    assert_eq!(
        doc.set_effect_input(a, "dot", "radius", Some(Value::Number(f32::NAN))),
        Err(EffectInputError::Value)
    );
    assert_eq!(
        doc.set_effect_input(a, "dot", "color", Some(Value::Number(1.0))),
        Err(EffectInputError::Type)
    );
    assert_eq!(
        doc.set_effect_input(a, "dot", "missing", None),
        Err(EffectInputError::Parameter)
    );
    let mut reload = Document::from_html("reload", PAGE);
    reload.set_effects(doc.effects().clone());
    reload.keep_state_from(&doc);
    let next = reload.element_by_id("a").unwrap();
    assert_eq!(
        reload.effect_input(next, "dot", "color"),
        doc.effect_input(a, "dot", "color")
    );
    reload.register_effect("dot", Dot);
    assert_eq!(reload.effect_input(next, "dot", "color"), None);
    doc.remove(a).unwrap();
    assert_eq!(doc.effect_input(a, "dot", "color"), None);
    assert_eq!(
        doc.set_effect_input(a, "dot", "radius", None),
        Err(EffectInputError::Element)
    );
}
