//! Telling a restyle that changes only colors from one that changes more.

use crate::computed::ComputedStyle;

/// Whether `a` and `b` differ in nothing but their colors: `color`, `background-color`, the border colors,
/// `outline-color`, whether it sets its color (which says only whose color transition its text follows) and
/// custom properties (which paint reads only through effects). Paint can then rewrite a box's colors in place.
/// Every field is named here, so a new one has to be sorted into one group or the other.
pub fn only_colors_differ(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    let ComputedStyle {
        display,
        position,
        z_index,
        inset,
        width,
        height,
        min_width,
        min_height,
        max_width,
        max_height,
        aspect_ratio,
        box_sizing,
        float,
        clear,
        contain,
        overflow_x,
        overflow_y,
        text_overflow,
        margin,
        padding,
        row_gap,
        column_gap,
        flex_direction,
        flex_wrap,
        flex_line_count,
        flex_grow,
        flex_shrink,
        flex_basis,
        justify_content,
        align_content,
        align_items,
        align_self,
        justify_items,
        justify_self,
        grid_template_columns,
        grid_template_rows,
        grid_template_areas,
        grid_auto_columns,
        grid_auto_rows,
        grid_column,
        grid_row,
        grid_auto_flow,
        background_color: _,
        background_image,
        background_position,
        background_size,
        background_repeat,
        border_width,
        border_style,
        border_color: _,
        border_radius,
        box_shadow,
        outline_width,
        outline_style,
        outline_color: _,
        outline_offset,
        opacity,
        isolation,
        filter,
        backdrop_filter,
        effect,
        transform,
        transform_origin,
        clip_path,
        mask,
        mask_type,
        border_image,
        transitions,
        animations,
        color: _,
        color_set: _,
        font_family,
        font_size,
        font_weight,
        font_style,
        line_height,
        text_align,
        direction,
        white_space,
        overflow_wrap,
        word_break,
        text_transform,
        text_shadow,
        letter_spacing,
        vertical_align,
        text_decoration_line,
        text_decoration_color,
        text_decoration_style,
        decorations,
        object_fit,
        object_position,
        image_rendering,
        image_tint,
        visibility,
        cursor,
        pointer_events,
        user_select,
        touch_action,
        scrollbar_width,
        scrollbar_color,
        svg,
        custom: _,
        content,
        generated,
    } = a;
    *display == b.display
        && *position == b.position
        && *z_index == b.z_index
        && *inset == b.inset
        && *width == b.width
        && *height == b.height
        && *min_width == b.min_width
        && *min_height == b.min_height
        && *max_width == b.max_width
        && *max_height == b.max_height
        && *aspect_ratio == b.aspect_ratio
        && *box_sizing == b.box_sizing
        && *float == b.float
        && *clear == b.clear
        && *contain == b.contain
        && *overflow_x == b.overflow_x
        && *overflow_y == b.overflow_y
        && *text_overflow == b.text_overflow
        && *margin == b.margin
        && *padding == b.padding
        && *row_gap == b.row_gap
        && *column_gap == b.column_gap
        && *flex_direction == b.flex_direction
        && *flex_wrap == b.flex_wrap
        && *flex_line_count == b.flex_line_count
        && *flex_grow == b.flex_grow
        && *flex_shrink == b.flex_shrink
        && *flex_basis == b.flex_basis
        && *justify_content == b.justify_content
        && *align_content == b.align_content
        && *align_items == b.align_items
        && *align_self == b.align_self
        && *justify_items == b.justify_items
        && *justify_self == b.justify_self
        && *grid_template_columns == b.grid_template_columns
        && *grid_template_rows == b.grid_template_rows
        && *grid_template_areas == b.grid_template_areas
        && *grid_auto_columns == b.grid_auto_columns
        && *grid_auto_rows == b.grid_auto_rows
        && *grid_column == b.grid_column
        && *grid_row == b.grid_row
        && *grid_auto_flow == b.grid_auto_flow
        && *background_image == b.background_image
        && *background_position == b.background_position
        && *background_size == b.background_size
        && *background_repeat == b.background_repeat
        && *border_width == b.border_width
        && *border_style == b.border_style
        && *border_radius == b.border_radius
        && *box_shadow == b.box_shadow
        && *outline_width == b.outline_width
        && *outline_style == b.outline_style
        && *outline_offset == b.outline_offset
        && *opacity == b.opacity
        && *isolation == b.isolation
        && *filter == b.filter
        && *backdrop_filter == b.backdrop_filter
        && *effect == b.effect
        && *transform == b.transform
        && *transform_origin == b.transform_origin
        && *clip_path == b.clip_path
        && *mask == b.mask
        && *mask_type == b.mask_type
        && *border_image == b.border_image
        && *transitions == b.transitions
        && *animations == b.animations
        && *font_family == b.font_family
        && *font_size == b.font_size
        && *font_weight == b.font_weight
        && *font_style == b.font_style
        && *line_height == b.line_height
        && *text_align == b.text_align
        && *direction == b.direction
        && *white_space == b.white_space
        && *overflow_wrap == b.overflow_wrap
        && *word_break == b.word_break
        && *text_transform == b.text_transform
        && *text_shadow == b.text_shadow
        && *letter_spacing == b.letter_spacing
        && *vertical_align == b.vertical_align
        && *text_decoration_line == b.text_decoration_line
        && *text_decoration_color == b.text_decoration_color
        && *text_decoration_style == b.text_decoration_style
        && *decorations == b.decorations
        && *object_fit == b.object_fit
        && *object_position == b.object_position
        && *image_rendering == b.image_rendering
        && *image_tint == b.image_tint
        && *visibility == b.visibility
        && *cursor == b.cursor
        && *pointer_events == b.pointer_events
        && *user_select == b.user_select
        && *touch_action == b.touch_action
        && *scrollbar_width == b.scrollbar_width
        && *scrollbar_color == b.scrollbar_color
        && *svg == b.svg
        && *content == b.content
        && *generated == b.generated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{Color, ColorValue, Length};
    use std::sync::Arc;

    #[test]
    fn only_colors_and_custom_properties_may_differ() {
        let a = ComputedStyle::initial();
        let mut b = a.clone();
        b.color = Color::WHITE;
        b.background_color = ColorValue::Color(Color::BLACK);
        b.border_color = [ColorValue::Color(Color::WHITE); 4];
        b.outline_color = ColorValue::Color(Color::BLACK);
        b.custom = Arc::from([(Arc::from("--panel"), Arc::from("#123"))]);
        assert!(only_colors_differ(&a, &b));
        let mut c = b.clone();
        c.opacity = 0.5;
        assert!(!only_colors_differ(&a, &c), "opacity is more than a color");
        let mut c = b.clone();
        c.outline_width = Length::Px(5.0);
        assert!(!only_colors_differ(&a, &c));
        let mut c = b;
        c.color_set = !a.color_set;
        assert!(only_colors_differ(&a, &c), "a color set or inherited is still a color");
        c.font_size = 40.0;
        assert!(!only_colors_differ(&a, &c));
    }
}
