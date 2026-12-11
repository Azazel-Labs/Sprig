//! Applying a declaration to a computed style.

use super::*;

/// Whether a declaration resolves before the others: font size (other lengths' `em` depends on it) and custom
/// properties.
pub fn is_early(d: &Decl) -> bool {
    matches!(d, Decl::FontSize(_) | Decl::Wide("font-size", _) | Decl::Custom(..))
}

/// Whether a declaration's computed value depends on the viewport's size: a font size or line height in a
/// viewport unit (other lengths stay relative until layout).
pub fn uses_viewport(d: &Decl) -> bool {
    match d {
        // Explicit inheritance can freeze a parent's viewport-relative lengths into pixels.
        Decl::Wide(name, CssWide::Inherit | CssWide::Unset | CssWide::Revert) => wide::freezes_lengths(name),
        Decl::FontSize(FontSizeValue::Length(l))
        | Decl::LineHeight(LineHeightValue::Length(l))
        | Decl::LetterSpacing(l)
        | Decl::VerticalAlignLength(l) => l.uses_viewport(),
        Decl::TextShadow(v) => v.iter().any(|s| [s.x, s.y, s.blur].iter().any(|l| l.uses_viewport())),
        _ => false,
    }
}

/// Applies a declaration to `s`, whose parent's computed style is `parent`.
/// The style's animations, to set one of: made (from the initial ones) if it has none, and its own.
pub(crate) fn animations(s: &mut ComputedStyle) -> &mut Animations {
    Arc::make_mut(s.animations.get_or_insert_with(|| Arc::new(Animations::initial())))
}

/// The style's border image, to set one of its parts: made (from the initial one) if it has none, and its own.
pub(crate) fn border_image(s: &mut ComputedStyle) -> &mut crate::border_image::BorderImage {
    Arc::make_mut(
        s.border_image
            .get_or_insert_with(|| Arc::new(crate::border_image::BorderImage::initial())),
    )
}

/// The style's transitions, to set one of: made (from the initial ones) if it has none, and its own.
pub(crate) fn transitions(s: &mut ComputedStyle) -> &mut Transitions {
    Arc::make_mut(s.transitions.get_or_insert_with(|| Arc::new(Transitions::initial())))
}

pub fn apply(s: &mut ComputedStyle, d: &Decl, parent: &ComputedStyle, root: Root, viewport: (f32, f32)) {
    match d {
        Decl::Wide(name, keyword) => wide::apply(s, name, *keyword, parent, root, viewport),
        Decl::Display(v) => s.display = *v,
        Decl::Position(v) => s.position = *v,
        Decl::ZIndex(v) => s.z_index = *v,
        Decl::Inset(i, v) => s.inset[*i] = *v,
        Decl::Width(v) => s.width = *v,
        Decl::Height(v) => s.height = *v,
        Decl::MinWidth(v) => s.min_width = *v,
        Decl::MinHeight(v) => s.min_height = *v,
        Decl::MaxWidth(v) => s.max_width = *v,
        Decl::MaxHeight(v) => s.max_height = *v,
        Decl::AspectRatio(v) => s.aspect_ratio = *v,
        Decl::BoxSizing(v) => s.box_sizing = *v,
        Decl::Float(v) => s.float = *v,
        Decl::Clear(v) => s.clear = *v,
        Decl::Contain(v) => s.contain = *v,
        Decl::OverflowX(v) => s.overflow_x = *v,
        Decl::OverflowY(v) => s.overflow_y = *v,
        Decl::Margin(i, v) => s.margin[*i] = *v,
        Decl::Padding(i, v) => s.padding[*i] = *v,
        Decl::RowGap(v) => s.row_gap = *v,
        Decl::ColumnGap(v) => s.column_gap = *v,
        Decl::FlexDirection(v) => s.flex_direction = *v,
        Decl::FlexWrap(v) => s.flex_wrap = *v,
        Decl::FlexLineCount(v) => s.flex_line_count = *v,
        Decl::FlexGrow(v) => s.flex_grow = *v,
        Decl::FlexShrink(v) => s.flex_shrink = *v,
        Decl::FlexBasis(v) => s.flex_basis = *v,
        Decl::JustifyContent(v) => s.justify_content = *v,
        Decl::AlignContent(v) => s.align_content = *v,
        Decl::AlignItems(v) => s.align_items = *v,
        Decl::AlignSelf(v) => s.align_self = *v,
        Decl::JustifyItems(v) => s.justify_items = *v,
        Decl::JustifySelf(v) => s.justify_self = *v,
        Decl::GridTemplateColumns(v) => s.grid_template_columns = v.clone(),
        Decl::GridTemplateRows(v) => s.grid_template_rows = v.clone(),
        Decl::GridAutoColumns(v) => s.grid_auto_columns = v.clone(),
        Decl::GridAutoRows(v) => s.grid_auto_rows = v.clone(),
        Decl::GridTemplateAreas(v) => s.grid_template_areas = v.clone(),
        Decl::GridColumnStart(v) => s.grid_column.0 = v.clone(),
        Decl::GridColumnEnd(v) => s.grid_column.1 = v.clone(),
        Decl::GridRowStart(v) => s.grid_row.0 = v.clone(),
        Decl::GridRowEnd(v) => s.grid_row.1 = v.clone(),
        Decl::GridAutoFlow(v) => s.grid_auto_flow = *v,
        Decl::BackgroundColor(v) => s.background_color = *v,
        Decl::BackgroundImage(v) => s.background_image = v.clone(),
        Decl::BackgroundPosition(v) => s.background_position = v.clone(),
        Decl::BackgroundSize(v) => s.background_size = v.clone(),
        Decl::BackgroundRepeat(v) => s.background_repeat = v.clone(),
        Decl::BorderWidth(i, v) => s.border_width[*i] = *v,
        Decl::BorderStyle(i, v) => s.border_style[*i] = *v,
        Decl::BorderColor(i, v) => s.border_color[*i] = *v,
        Decl::OutlineWidth(v) => s.outline_width = *v,
        Decl::OutlineStyle(v) => s.outline_style = *v,
        Decl::OutlineColor(v) => s.outline_color = *v,
        Decl::OutlineOffset(v) => s.outline_offset = *v,
        Decl::BorderRadius(i, v) => s.border_radius[*i] = *v,
        Decl::BoxShadow(v) => s.box_shadow = v.clone(),
        Decl::TextShadow(v) => {
            // Lengths in pixels here, so text that inherits the shadow keeps its size.
            let ctx = s.length_ctx(root, viewport);
            let px = |l: Length| Length::Px(l.resolve(s.font_size, &ctx));
            s.text_shadow = if v
                .iter()
                .all(|sh| [sh.x, sh.y, sh.blur].iter().all(|l| matches!(l, Length::Px(_))))
            {
                v.clone()
            } else {
                v.iter()
                    .map(|sh| Shadow {
                        x: px(sh.x),
                        y: px(sh.y),
                        blur: px(sh.blur),
                        ..*sh
                    })
                    .collect()
            };
        }
        Decl::Opacity(v) => s.opacity = *v,
        Decl::Isolation(v) => s.isolation = *v,
        Decl::Filter(v) => s.filter = v.clone(),
        Decl::BackdropFilter(v) => s.backdrop_filter = v.clone(),
        Decl::Effect(v) => s.effect = v.clone(),
        Decl::TransitionProperty(v) => transitions(s).property = v.clone(),
        Decl::TransitionDuration(v) => transitions(s).duration = v.clone(),
        Decl::TransitionDelay(v) => transitions(s).delay = v.clone(),
        Decl::TransitionTimingFunction(v) => transitions(s).easing = v.clone(),
        Decl::AnimationName(v) => animations(s).name = v.clone(),
        Decl::AnimationDuration(v) => animations(s).duration = v.clone(),
        Decl::AnimationTimingFunction(v) => animations(s).easing = v.clone(),
        Decl::AnimationDelay(v) => animations(s).delay = v.clone(),
        Decl::AnimationIterationCount(v) => animations(s).iterations = v.clone(),
        Decl::AnimationDirection(v) => animations(s).direction = v.clone(),
        Decl::AnimationFillMode(v) => animations(s).fill = v.clone(),
        Decl::AnimationPlayState(v) => animations(s).paused = v.clone(),
        Decl::Transform(v) => s.transform = v.clone(),
        Decl::TransformOrigin(x, y) => s.transform_origin = (*x, *y),
        Decl::Color(v) => {
            s.color = v.resolve(parent.color);
            s.color_set = matches!(v, ColorValue::Color(_));
        }
        Decl::FontFamily(v) => s.font_family = v.clone(),
        Decl::FontSize(v) => {
            let base = parent.font_size;
            s.font_size = match *v {
                FontSizeValue::Px(px) => px,
                FontSizeValue::Smaller => base / 1.2,
                FontSizeValue::Larger => base * 1.2,
                FontSizeValue::Length(l) => {
                    // `em`, `lh` and percentages are of the parent's font size and line height here.
                    let ctx = LengthCtx {
                        font_size: base,
                        line_height: parent.lh(),
                        root_font_size: root.font_size,
                        root_line_height: root.line_height,
                        viewport,
                    };
                    l.resolve(base, &ctx)
                }
            }
        }
        Decl::FontWeight(v) => {
            let w = parent.font_weight;
            s.font_weight = match *v {
                FontWeightValue::Absolute(n) => n,
                FontWeightValue::Bolder if w < 350 => 400,
                FontWeightValue::Bolder if w < 550 => 700,
                FontWeightValue::Bolder => 900,
                FontWeightValue::Lighter if w < 550 => 100,
                FontWeightValue::Lighter if w < 750 => 400,
                FontWeightValue::Lighter => 700,
            }
        }
        Decl::FontStyle(v) => s.font_style = *v,
        Decl::LineHeight(v) => {
            s.line_height = match *v {
                LineHeightValue::Normal => LineHeight::Normal,
                LineHeightValue::Number(n) => LineHeight::Number(n),
                LineHeightValue::Length(l) => {
                    // Percentages are of the font size, and `lh` of the parent's line height.
                    let ctx = LengthCtx {
                        line_height: parent.lh(),
                        ..s.length_ctx(root, viewport)
                    };
                    LineHeight::Px(l.resolve(s.font_size, &ctx))
                }
            }
        }
        Decl::TextAlign(v) => s.text_align = *v,
        Decl::Direction(v) => s.direction = *v,
        Decl::WhiteSpace(v) => s.white_space = *v,
        Decl::OverflowWrap(v) => s.overflow_wrap = *v,
        Decl::WordBreak(v) => s.word_break = *v,
        Decl::TextOverflow(v) => s.text_overflow = *v,
        Decl::TextTransform(v) => s.text_transform = *v,
        // Computed to pixels where it's declared, so descendants with another font size inherit those pixels;
        // a percentage is of the font size, as CSS Text 4 has it.
        Decl::LetterSpacing(l) => s.letter_spacing = l.resolve(s.font_size, &s.length_ctx(root, viewport)),
        Decl::Content(v) => s.content = v.clone(),
        Decl::VerticalAlign(v) => s.vertical_align = *v,
        Decl::VerticalAlignLength(Length::Percent(p)) => s.vertical_align = VerticalAlign::Percent(*p),
        Decl::VerticalAlignLength(l) => {
            s.vertical_align = VerticalAlign::Px(l.resolve(s.font_size, &s.length_ctx(root, viewport)));
        }
        Decl::TextDecorationLine(v) => s.text_decoration_line = *v,
        Decl::TextDecorationColor(v) => s.text_decoration_color = *v,
        Decl::TextDecorationStyle(v) => s.text_decoration_style = *v,
        Decl::Visibility(v) => s.visibility = *v,
        Decl::ObjectFit(v) => s.object_fit = *v,
        Decl::ObjectPosition(v) => s.object_position = *v,
        Decl::ImageRendering(v) => s.image_rendering = *v,
        Decl::ImageTint(v) => s.image_tint = *v,
        Decl::BorderImageSource(v) => {
            if v.is_some() || s.border_image.is_some() {
                border_image(s).source = v.clone();
            }
        }
        Decl::BorderImageSlice(v, fill) => (border_image(s).slice, border_image(s).fill) = (*v, *fill),
        Decl::BorderImageWidth(v) => border_image(s).width = *v,
        Decl::BorderImageOutset(v) => border_image(s).outset = *v,
        Decl::BorderImageRepeat(v) => border_image(s).repeat = *v,
        Decl::Cursor(v) => s.cursor = v.clone(),
        Decl::PointerEvents(v) => s.pointer_events = *v,
        Decl::UserSelect(v) => {
            if let Some(v) = v {
                s.user_select = *v;
            }
        }
        Decl::TouchAction(v) => s.touch_action = *v,
        Decl::ScrollbarWidth(v) => s.scrollbar_width = *v,
        Decl::ScrollbarColor(v) => s.scrollbar_color = *v,
        Decl::Fill(v) => Arc::make_mut(&mut s.svg).fill = v.clone(),
        Decl::FillRule(v) => Arc::make_mut(&mut s.svg).fill_rule = *v,
        Decl::FillOpacity(v) => Arc::make_mut(&mut s.svg).fill_opacity = *v,
        Decl::Stroke(v) => Arc::make_mut(&mut s.svg).stroke = v.clone(),
        Decl::StopColor(v) => Arc::make_mut(&mut s.svg).stop_color = *v,
        Decl::StopOpacity(v) => Arc::make_mut(&mut s.svg).stop_opacity = *v,
        Decl::ClipRule(v) => Arc::make_mut(&mut s.svg).clip_rule = *v,
        Decl::ClipPath(v) => s.clip_path = v.clone(),
        Decl::Mask(v) => s.mask = v.clone(),
        Decl::MaskType(v) => s.mask_type = *v,
        Decl::StrokeWidth(v) => Arc::make_mut(&mut s.svg).stroke_width = *v,
        Decl::StrokeLinecap(v) => Arc::make_mut(&mut s.svg).stroke_linecap = *v,
        Decl::TextAnchor(v) => Arc::make_mut(&mut s.svg).text_anchor = *v,
        Decl::DominantBaseline(v) => Arc::make_mut(&mut s.svg).dominant_baseline = *v,
        Decl::StrokeLinejoin(v) => Arc::make_mut(&mut s.svg).stroke_linejoin = *v,
        Decl::StrokeMiterlimit(v) => Arc::make_mut(&mut s.svg).stroke_miterlimit = *v,
        Decl::StrokeDasharray(v) => Arc::make_mut(&mut s.svg).stroke_dasharray = v.clone(),
        Decl::StrokeDashoffset(v) => Arc::make_mut(&mut s.svg).stroke_dashoffset = *v,
        Decl::StrokeOpacity(v) => Arc::make_mut(&mut s.svg).stroke_opacity = *v,
        Decl::Custom(..) | Decl::CustomWide(..) | Decl::Pending { .. } => {}
    }
}
