//! CSS-wide keywords: expand shorthands once, then copy one computed property.

use super::*;
use std::sync::LazyLock;

/// These copies resolve lengths that ordinary computed styles leave relative until layout or paint.
pub(super) fn freezes_lengths(name: &str) -> bool {
    matches!(
        name,
        "top"
            | "right"
            | "bottom"
            | "left"
            | "width"
            | "height"
            | "min-width"
            | "min-height"
            | "max-width"
            | "max-height"
            | "row-gap"
            | "column-gap"
            | "flex-basis"
            | "background-image"
            | "background-position"
            | "background-size"
            | "box-shadow"
            | "filter"
            | "backdrop-filter"
            | "transform"
            | "transform-origin"
            | "object-position"
            | "clip-path"
            | "mask"
            | "mask-image"
            | "stroke-width"
            | "stroke-dasharray"
            | "stroke-dashoffset"
            | "outline-width"
            | "outline-offset"
            | "border-image-source"
            | "border-image-width"
            | "border-image-outset"
            | "grid-template-columns"
            | "grid-template-rows"
            | "grid-auto-columns"
            | "grid-auto-rows"
    ) || name.starts_with("margin-")
        || name.starts_with("padding-")
        || name.starts_with("border-") && (name.ends_with("-width") || name.ends_with("-radius"))
}

pub(super) fn expand(name: &'static str, keyword: CssWide, out: &mut Vec<Decl>) {
    let names: &[&'static str] = match name {
        "inset" => &["top", "right", "bottom", "left"],
        "overflow" => &["overflow-x", "overflow-y"],
        "margin" => &["margin-top", "margin-right", "margin-bottom", "margin-left"],
        "padding" => &["padding-top", "padding-right", "padding-bottom", "padding-left"],
        "gap" => &["row-gap", "column-gap"],
        "flex" => &["flex-grow", "flex-shrink", "flex-basis"],
        "flex-flow" => &["flex-direction", "flex-wrap"],
        "place-content" => &["align-content", "justify-content"],
        "place-items" => &["align-items", "justify-items"],
        "place-self" => &["align-self", "justify-self"],
        "grid-template" => &["grid-template-rows", "grid-template-columns", "grid-template-areas"],
        "grid-area" => &["grid-row-start", "grid-column-start", "grid-row-end", "grid-column-end"],
        "grid-row" => &["grid-row-start", "grid-row-end"],
        "grid-column" => &["grid-column-start", "grid-column-end"],
        "background" => &[
            "background-color",
            "background-image",
            "background-position",
            "background-size",
            "background-repeat",
        ],
        "border" => &["border-width", "border-style", "border-color", "border-image"],
        "border-width" => &[
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
        ],
        "border-style" => &[
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
        ],
        "border-color" => &[
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ],
        "border-top" => &["border-top-width", "border-top-style", "border-top-color"],
        "border-right" => &["border-right-width", "border-right-style", "border-right-color"],
        "border-bottom" => &["border-bottom-width", "border-bottom-style", "border-bottom-color"],
        "border-left" => &["border-left-width", "border-left-style", "border-left-color"],
        "border-radius" => &[
            "border-top-left-radius",
            "border-top-right-radius",
            "border-bottom-right-radius",
            "border-bottom-left-radius",
        ],
        "border-image" => &[
            "border-image-source",
            "border-image-slice",
            "border-image-width",
            "border-image-outset",
            "border-image-repeat",
        ],
        "outline" => &["outline-width", "outline-style", "outline-color"],
        "font" => &["font-style", "font-weight", "font-size", "line-height", "font-family"],
        "text-decoration" => &["text-decoration-line", "text-decoration-style", "text-decoration-color"],
        "transition" => &[
            "transition-property",
            "transition-duration",
            "transition-delay",
            "transition-timing-function",
            "transition-behavior",
        ],
        "animation" => &[
            "animation-name",
            "animation-duration",
            "animation-delay",
            "animation-timing-function",
            "animation-iteration-count",
            "animation-direction",
            "animation-fill-mode",
            "animation-play-state",
        ],
        _ => {
            out.push(Decl::Wide(name, keyword));
            return;
        }
    };
    for &name in names {
        expand(name, keyword, out);
    }
}

pub(super) fn apply(
    s: &mut ComputedStyle,
    name: &str,
    keyword: CssWide,
    parent: &ComputedStyle,
    root: Root,
    viewport: (f32, f32),
) {
    static INITIAL: LazyLock<ComputedStyle> = LazyLock::new(ComputedStyle::initial);
    let inherit = keyword == CssWide::Inherit
        || matches!(keyword, CssWide::Unset | CssWide::Revert) && spec(name).is_some_and(|p| p.inherited);
    let p = if inherit { parent } else { &INITIAL };
    let ctx = p.length_ctx(root, viewport);
    macro_rules! copy {
        ($field:ident) => {
            s.$field.clone_from(&p.$field)
        };
    }
    macro_rules! value {
        ($v:expr) => {
            super::wide_values::get(&$v, &ctx, p.color, inherit)
        };
    }
    macro_rules! resolved {
        ($field:ident) => {
            s.$field = value!(p.$field)
        };
    }
    macro_rules! motion {
        ($helper:ident, $field:ident, $ty:ident) => {{
            let initial = $ty::initial();
            let from = p.$helper.as_deref().unwrap_or(&initial);
            super::apply::$helper(s).$field.clone_from(&from.$field);
            if s.$helper.as_deref() == Some(&initial) {
                s.$helper = None;
            }
        }};
    }
    match name {
        "display" => copy!(display),
        "position" => copy!(position),
        "z-index" => copy!(z_index),
        "top" | "right" | "bottom" | "left" => {
            let i = side(name);
            s.inset[i] = value!(p.inset[i]);
        }
        "width" => resolved!(width),
        "height" => resolved!(height),
        "min-width" => resolved!(min_width),
        "min-height" => resolved!(min_height),
        "max-width" => resolved!(max_width),
        "max-height" => resolved!(max_height),
        "aspect-ratio" => copy!(aspect_ratio),
        "box-sizing" => copy!(box_sizing),
        "float" => copy!(float),
        "clear" => copy!(clear),
        "contain" => copy!(contain),
        "overflow-x" => copy!(overflow_x),
        "overflow-y" => copy!(overflow_y),
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            let i = side(name);
            s.margin[i] = value!(p.margin[i]);
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            let i = side(name);
            s.padding[i] = value!(p.padding[i]);
        }
        "row-gap" => resolved!(row_gap),
        "column-gap" => resolved!(column_gap),
        "flex-direction" => copy!(flex_direction),
        "flex-wrap" => copy!(flex_wrap),
        "flex-line-count" => copy!(flex_line_count),
        "flex-grow" => copy!(flex_grow),
        "flex-shrink" => copy!(flex_shrink),
        "flex-basis" => resolved!(flex_basis),
        "justify-content" => copy!(justify_content),
        "align-content" => copy!(align_content),
        "align-items" => copy!(align_items),
        "align-self" => copy!(align_self),
        "justify-items" => copy!(justify_items),
        "justify-self" => copy!(justify_self),
        "grid-template-columns" => resolved!(grid_template_columns),
        "grid-template-rows" => resolved!(grid_template_rows),
        "grid-template-areas" => copy!(grid_template_areas),
        "grid-auto-columns" => resolved!(grid_auto_columns),
        "grid-auto-rows" => resolved!(grid_auto_rows),
        "grid-auto-flow" => copy!(grid_auto_flow),
        "grid-column-start" => s.grid_column.0.clone_from(&p.grid_column.0),
        "grid-column-end" => s.grid_column.1.clone_from(&p.grid_column.1),
        "grid-row-start" => s.grid_row.0.clone_from(&p.grid_row.0),
        "grid-row-end" => s.grid_row.1.clone_from(&p.grid_row.1),
        "background-color" => resolved!(background_color),
        "background-image" => resolved!(background_image),
        "background-position" => resolved!(background_position),
        "background-size" => resolved!(background_size),
        "background-repeat" => copy!(background_repeat),
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            let i = side(name);
            s.border_width[i] = value!(p.border_width[i]);
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            let i = side(name);
            s.border_style[i] = p.border_style[i];
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            let i = side(name);
            s.border_color[i] = value!(p.border_color[i]);
        }
        "border-top-left-radius" => s.border_radius[0] = value!(p.border_radius[0]),
        "border-top-right-radius" => s.border_radius[1] = value!(p.border_radius[1]),
        "border-bottom-right-radius" => s.border_radius[2] = value!(p.border_radius[2]),
        "border-bottom-left-radius" => s.border_radius[3] = value!(p.border_radius[3]),
        "outline-width" => resolved!(outline_width),
        "outline-style" => copy!(outline_style),
        "outline-color" => resolved!(outline_color),
        "outline-offset" => resolved!(outline_offset),
        "box-shadow" => resolved!(box_shadow),
        "text-shadow" => resolved!(text_shadow),
        "opacity" => copy!(opacity),
        "isolation" => copy!(isolation),
        "filter" => resolved!(filter),
        "backdrop-filter" => resolved!(backdrop_filter),
        "effect" => copy!(effect),
        "transform" => resolved!(transform),
        "transform-origin" => resolved!(transform_origin),
        "color" => {
            s.color = p.color;
            s.color_set = !inherit;
        }
        "font-family" => copy!(font_family),
        "font-size" => copy!(font_size),
        "font-weight" => copy!(font_weight),
        "font-style" => copy!(font_style),
        "line-height" => copy!(line_height),
        "text-align" => copy!(text_align),
        "direction" => copy!(direction),
        "white-space" => copy!(white_space),
        "overflow-wrap" | "word-wrap" => copy!(overflow_wrap),
        "word-break" => copy!(word_break),
        "text-overflow" => copy!(text_overflow),
        "text-transform" => copy!(text_transform),
        "letter-spacing" => copy!(letter_spacing),
        "content" => copy!(content),
        "vertical-align" => copy!(vertical_align),
        "text-decoration-line" => copy!(text_decoration_line),
        "text-decoration-color" => resolved!(text_decoration_color),
        "text-decoration-style" => copy!(text_decoration_style),
        "visibility" => copy!(visibility),
        "object-fit" => copy!(object_fit),
        "object-position" => resolved!(object_position),
        "image-rendering" => copy!(image_rendering),
        "image-tint" => resolved!(image_tint),
        "cursor" => copy!(cursor),
        "pointer-events" => copy!(pointer_events),
        "user-select" => copy!(user_select),
        "touch-action" => copy!(touch_action),
        "scrollbar-width" => copy!(scrollbar_width),
        "scrollbar-color" => resolved!(scrollbar_color),
        "clip-path" => resolved!(clip_path),
        "mask" | "mask-image" => resolved!(mask),
        "mask-type" => copy!(mask_type),
        "fill" => Arc::make_mut(&mut s.svg).fill = value!(p.svg.fill),
        "stroke" => Arc::make_mut(&mut s.svg).stroke = value!(p.svg.stroke),
        "fill-rule" => Arc::make_mut(&mut s.svg).fill_rule = p.svg.fill_rule,
        "fill-opacity" => Arc::make_mut(&mut s.svg).fill_opacity = p.svg.fill_opacity,
        "clip-rule" => Arc::make_mut(&mut s.svg).clip_rule = p.svg.clip_rule,
        "stop-color" => Arc::make_mut(&mut s.svg).stop_color = value!(p.svg.stop_color),
        "stop-opacity" => Arc::make_mut(&mut s.svg).stop_opacity = p.svg.stop_opacity,
        "stroke-width" => Arc::make_mut(&mut s.svg).stroke_width = value!(p.svg.stroke_width),
        "stroke-linecap" => Arc::make_mut(&mut s.svg).stroke_linecap = p.svg.stroke_linecap,
        "stroke-linejoin" => Arc::make_mut(&mut s.svg).stroke_linejoin = p.svg.stroke_linejoin,
        "stroke-miterlimit" => Arc::make_mut(&mut s.svg).stroke_miterlimit = p.svg.stroke_miterlimit,
        "stroke-dasharray" => Arc::make_mut(&mut s.svg).stroke_dasharray = value!(p.svg.stroke_dasharray),
        "stroke-dashoffset" => Arc::make_mut(&mut s.svg).stroke_dashoffset = value!(p.svg.stroke_dashoffset),
        "stroke-opacity" => Arc::make_mut(&mut s.svg).stroke_opacity = p.svg.stroke_opacity,
        "text-anchor" => Arc::make_mut(&mut s.svg).text_anchor = p.svg.text_anchor,
        "dominant-baseline" => Arc::make_mut(&mut s.svg).dominant_baseline = p.svg.dominant_baseline,
        "transition-property" => motion!(transitions, property, Transitions),
        "transition-duration" => motion!(transitions, duration, Transitions),
        "transition-delay" => motion!(transitions, delay, Transitions),
        "transition-timing-function" => motion!(transitions, easing, Transitions),
        // Discrete transitions are accepted but not implemented, just as for ordinary values.
        "transition-behavior" => {}
        "animation-name" => motion!(animations, name, Animations),
        "animation-duration" => motion!(animations, duration, Animations),
        "animation-delay" => motion!(animations, delay, Animations),
        "animation-timing-function" => motion!(animations, easing, Animations),
        "animation-iteration-count" => motion!(animations, iterations, Animations),
        "animation-direction" => motion!(animations, direction, Animations),
        "animation-fill-mode" => motion!(animations, fill, Animations),
        "animation-play-state" => motion!(animations, paused, Animations),
        name if name.starts_with("border-image-") => {
            let initial = crate::border_image::BorderImage::initial();
            let from = p.border_image.as_deref().unwrap_or(&initial);
            let to = border_image(s);
            match name {
                "border-image-source" => to.source = value!(from.source),
                "border-image-slice" => {
                    to.slice = from.slice;
                    to.fill = from.fill;
                }
                "border-image-width" => to.width = value!(from.width),
                "border-image-outset" => to.outset = value!(from.outset),
                "border-image-repeat" => to.repeat = from.repeat,
                _ => unreachable!("supported border image longhand"),
            }
            if *to == initial {
                s.border_image = None;
            }
        }
        _ => unreachable!("CSS-wide keyword on an unexpanded or unsupported property: {name}"),
    }
}

fn side(name: &str) -> usize {
    name.split('-')
        .find_map(|part| match part {
            "top" => Some(0),
            "right" => Some(1),
            "bottom" => Some(2),
            "left" => Some(3),
            _ => None,
        })
        .expect("a side property")
}
