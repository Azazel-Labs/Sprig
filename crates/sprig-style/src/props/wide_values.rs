//! Freeze the relative parts of an explicitly inherited computed value.

use super::*;
use crate::border_image::{ImageWidth, Outset};

pub(super) trait Inherited: Clone {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self;
}

pub(super) fn get<T: Inherited>(v: &T, ctx: &LengthCtx, color: Color, inherit: bool) -> T {
    if inherit { v.inherited(ctx, color) } else { v.clone() }
}

impl Inherited for Length {
    fn inherited(&self, ctx: &LengthCtx, _: Color) -> Self {
        match *self {
            Length::Calc(c) => c.computed(ctx),
            l => l.to_px(ctx).map_or(l, Length::Px),
        }
    }
}

impl Inherited for ColorValue {
    fn inherited(&self, _: &LengthCtx, color: Color) -> Self {
        ColorValue::Color(self.resolve(color))
    }
}

impl<T: Inherited> Inherited for Option<T> {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        self.as_ref().map(|v| v.inherited(ctx, color))
    }
}

impl<A: Inherited, B: Inherited> Inherited for (A, B) {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        (self.0.inherited(ctx, color), self.1.inherited(ctx, color))
    }
}

impl<T: Inherited, const N: usize> Inherited for [T; N] {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        std::array::from_fn(|i| self[i].inherited(ctx, color))
    }
}

impl<T: Inherited + PartialEq> Inherited for Arc<[T]> {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        let values: Vec<_> = self.iter().map(|v| v.inherited(ctx, color)).collect();
        if values.as_slice() == &**self {
            self.clone()
        } else {
            values.into()
        }
    }
}

impl<T: Inherited + PartialEq> Inherited for Arc<T> {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        let value = (**self).inherited(ctx, color);
        if value == **self { self.clone() } else { Arc::new(value) }
    }
}

macro_rules! length_variant {
    ($($ty:ty),+ $(,)?) => { $(
        impl Inherited for $ty {
            fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
                match *self { Self::Length(l) => Self::Length(l.inherited(ctx, color)), v => v }
            }
        }
    )+ };
}
length_variant!(LengthAuto, Size, Breadth, ShapeRadius, ImageWidth, Outset);

impl Inherited for BgSize {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match *self {
            Self::Size(x, y) => Self::Size(x.inherited(ctx, color), y.inherited(ctx, color)),
            v => v,
        }
    }
}

impl Inherited for Shadow {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        Self {
            x: self.x.inherited(ctx, color),
            y: self.y.inherited(ctx, color),
            blur: self.blur.inherited(ctx, color),
            spread: self.spread.inherited(ctx, color),
            color: self.color.inherited(ctx, color),
            ..*self
        }
    }
}

impl Inherited for FilterFn {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match *self {
            Self::Blur(l) => Self::Blur(l.inherited(ctx, color)),
            Self::DropShadow(s) => Self::DropShadow(s.inherited(ctx, color)),
            v => v,
        }
    }
}

impl Inherited for TransformFn {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match *self {
            Self::Translate(x, y) => Self::Translate(x.inherited(ctx, color), y.inherited(ctx, color)),
            v => v,
        }
    }
}

impl Inherited for TrackSize {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match *self {
            Self::MinMax(a, b) => Self::MinMax(a.inherited(ctx, color), b.inherited(ctx, color)),
            Self::FitContent(l) => Self::FitContent(l.inherited(ctx, color)),
        }
    }
}

impl Inherited for Track {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match self {
            Self::Single(s) => Self::Single(s.inherited(ctx, color)),
            Self::Repeat(n, tracks) => Self::Repeat(*n, tracks.iter().map(|v| v.inherited(ctx, color)).collect()),
            v => v.clone(),
        }
    }
}

impl Inherited for Gradient {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        let kind = match &self.kind {
            GradientKind::Linear { .. } => self.kind.clone(),
            GradientKind::Radial { circle, size, center } => GradientKind::Radial {
                circle: *circle,
                size: *size,
                center: center.inherited(ctx, color),
            },
            GradientKind::Conic { from, center } => GradientKind::Conic {
                from: *from,
                center: center.inherited(ctx, color),
            },
        };
        Self {
            kind,
            repeating: self.repeating,
            stops: self
                .stops
                .iter()
                .map(|s| GradientStop {
                    color: s.color.inherited(ctx, color),
                    position: s.position.inherited(ctx, color),
                })
                .collect(),
        }
    }
}

impl Inherited for BgImage {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match self {
            Self::Gradient(g) => Self::Gradient(g.inherited(ctx, color)),
            v => v.clone(),
        }
    }
}

impl Inherited for SvgFill {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match self {
            Self::Color(c) => Self::Color(c.inherited(ctx, color)),
            Self::Url { id, fallback } => Self::Url {
                id: id.clone(),
                fallback: fallback.inherited(ctx, color),
            },
            Self::None => Self::None,
        }
    }
}

impl Inherited for ClipPathValue {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match self {
            Self::Shape(s) => Self::Shape(s.inherited(ctx, color)),
            v => v.clone(),
        }
    }
}

impl Inherited for MaskValue {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match self {
            Self::Image(g) => Self::Image(g.inherited(ctx, color)),
            v => v.clone(),
        }
    }
}

impl Inherited for BasicShape {
    fn inherited(&self, ctx: &LengthCtx, color: Color) -> Self {
        match self {
            Self::Inset { insets, radii } => Self::Inset {
                insets: insets.inherited(ctx, color),
                radii: radii.inherited(ctx, color),
            },
            Self::Circle { radius, at } => Self::Circle {
                radius: radius.inherited(ctx, color),
                at: at.inherited(ctx, color),
            },
            Self::Ellipse { rx, ry, at } => Self::Ellipse {
                rx: rx.inherited(ctx, color),
                ry: ry.inherited(ctx, color),
                at: at.inherited(ctx, color),
            },
            Self::Polygon { rule, points } => Self::Polygon {
                rule: *rule,
                points: points.inherited(ctx, color),
            },
            v => v.clone(),
        }
    }
}
