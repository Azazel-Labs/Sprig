use super::*;
use crate::props::{self, CssWide};
use crate::token::tokenize;
use crate::values::{LengthCtx, Root};

#[test]
fn every_supported_property_accepts_whole_css_wide_keywords() {
    let parent = ComputedStyle::initial();
    for spec in props::PROPERTIES
        .iter()
        .filter(|p| p.status == sprig_dom::Status::Supported)
    {
        for word in ["inherit", "initial", "unset", "revert", "InHeRiT"] {
            let decls =
                props::parse(spec.name, &tokenize(word)).unwrap_or_else(|e| panic!("{}: {word}: {e:?}", spec.name));
            assert!(!decls.is_empty(), "{}: {word}", spec.name);
            let mut style = ComputedStyle::inherit(&parent);
            for d in &decls {
                props::apply(&mut style, d, &parent, Root::default(), (800.0, 600.0));
            }
        }
    }
    for (name, value) in [
        ("margin", "inherit 1px"),
        ("background", "red initial"),
        ("font", "unset serif"),
        ("color", "revert-layer"),
    ] {
        assert!(props::parse(name, &tokenize(value)).is_err(), "{name}: {value}");
    }
}

#[test]
fn cascade_resets_shorthands_in_order_and_inherits_computed_values() {
    let d = doc(
        "<div id='p'><button id='c'>text</button><span id='reset'>reset</span></div>",
        r"
        #p { color:red; font: bold 20px/1.5 sans-serif; width:2em; padding:1em 2em 3em 4em;
             border:3px solid currentColor; border-radius:1em 2em 3em 4em; opacity:0.4 }
        #c { font-size:10px; color:blue; color:inherit; width:inherit; padding:inherit; padding-left:7px;
             border:inherit; border-radius:inherit; opacity:inherit; line-height:inherit }
        #reset { color:green; color:initial; width:80px; width:unset; font:initial; padding:inherit; padding:unset }
    ",
    );
    assert!(d.diags.is_empty(), "{:?}", d.diags);
    let c = d.by_id("c");
    assert_eq!(c.color, Color::from_hex(0xff0000));
    assert!(!c.color_set);
    assert_eq!(c.width, Size::Length(Length::Px(40.0)));
    assert_eq!(c.padding, [20.0, 40.0, 60.0, 7.0].map(Length::Px));
    assert_eq!(c.border_width, [Length::Px(3.0); 4]);
    assert_eq!(c.border_radius, [20.0, 40.0, 60.0, 80.0].map(Length::Px));
    assert_eq!(c.border_color, [ColorValue::Color(d.by_id("p").color); 4]);
    assert_eq!(c.line_height, LineHeight::Number(1.5));
    assert_eq!(c.lh(), 15.0);
    assert_eq!(c.opacity, 0.4);
    let r = d.by_id("reset");
    let initial = ComputedStyle::initial();
    assert_eq!(r.color, initial.color);
    assert!(r.color_set);
    assert_eq!(r.width, initial.width);
    assert_eq!(r.font_size, initial.font_size);
    assert_eq!(r.font_weight, initial.font_weight);
    assert_eq!(r.padding, initial.padding);
}

#[test]
fn custom_keywords_and_var_fallbacks_follow_the_parent() {
    let d = doc(
        "<div id='p'><span id='c'></span><span id='reset'></span></div>",
        r"
        #p { --color:red; --size:25px; color:blue }
        #c { --color:green; --color:inherit; --size:unset; color:var(--color); width:var(--size) }
        #reset { --color:initial; --size:revert; color:var(--color, inherit); width:var(--size); opacity:var(--missing, initial) }
    ",
    );
    assert!(d.diags.is_empty(), "{:?}", d.diags);
    assert_eq!(d.by_id("c").color, Color::from_hex(0xff0000));
    assert_eq!(d.by_id("reset").color, d.by_id("p").color);
    assert_eq!(d.by_id("reset").custom_property("--color"), None);
    assert_eq!(d.by_id("reset").width, Size::Length(Length::Px(25.0)));
    assert_eq!(d.by_id("reset").opacity, 1.0);
}

#[test]
fn inherited_mixed_math_retains_percentages_but_freezes_parent_units() {
    let d = doc(
        "<div id='p'><div id='c'></div></div>",
        r"
        #p { font-size:20px; width:calc(50% + 2em); height:min(75%, 3em); background:linear-gradient(red 1em, currentColor 5em); color:blue }
        #c { font-size:10px; width:inherit; height:inherit; background:inherit; color:red }
    ",
    );
    assert!(d.diags.is_empty(), "{:?}", d.diags);
    let c = d.by_id("c");
    let ctx = LengthCtx {
        font_size: 10.0,
        line_height: 12.0,
        root_font_size: 16.0,
        root_line_height: 19.2,
        viewport: (800.0, 600.0),
    };
    let Size::Length(w) = c.width else { panic!() };
    let Size::Length(h) = c.height else { panic!() };
    assert_eq!(w.resolve(200.0, &ctx), 140.0);
    assert_eq!(h.resolve(200.0, &ctx), 60.0);
    assert_eq!(h.resolve(40.0, &ctx), 30.0);
    let crate::values::BgImage::Gradient(g) = &c.background_image.as_ref().unwrap()[0] else {
        panic!()
    };
    assert_eq!(g.stops[1].position, Some(Length::Px(100.0)));
    assert_eq!(g.stops[1].color, ColorValue::Color(d.by_id("p").color));
}

#[test]
fn parent_changes_restyle_explicitly_inherited_noninherited_properties() {
    let mut d = doc(
        "<div id='p'><div id='c'></div></div>",
        r"
        #p { width:30px; color:red } #p.changed { width:80px; color:blue }
        #c { width:inherit; color:unset }
    ",
    );
    d.add_class("p", "changed");
    assert_eq!(d.by_id("c").width, Size::Length(Length::Px(80.0)));
    assert_eq!(d.by_id("c").color, d.by_id("p").color);
    assert!(d.diags.is_empty(), "{:?}", d.diags);
}

#[test]
fn explicitly_inherited_custom_values_resolve_variables_on_the_parent() {
    let d = doc(
        "<div id='p'><div id='c'></div></div>",
        r"
        #p { --base:30px; --size:VAR(--base) }
        #c { --base:90px; --size:inherit; width:var(--size) }
    ",
    );
    assert!(d.diags.is_empty(), "{:?}", d.diags);
    assert_eq!(d.by_id("c").width, Size::Length(Length::Px(30.0)));
}

#[test]
fn wide_animation_declarations_are_keyframes_and_initial_clears_motion() {
    for name in ["color", "background-color", "border-left-color", "opacity", "transform"] {
        assert!(crate::transition::Animatable::of_decl(&Decl::Wide(name, CssWide::Initial)).is_some());
    }
    let d = doc(
        "<div id='c'></div>",
        r"
        #c { animation: pulse 1s; animation:initial; transition:opacity 1s; transition:initial;
             border-image:url(frame.png) 8 fill / 2px; border:initial }
    ",
    );
    assert!(d.diags.is_empty(), "{:?}", d.diags);
    let c = d.by_id("c");
    assert!(c.animations.is_none());
    assert!(c.transitions.is_none());
    assert!(c.border_image.is_none());
}
