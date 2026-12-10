//! Property grids: an inspector's rows of names and what edits them.

use sprig_components::DragSpec;

use crate::{Kind, Response, Ui, shown_part};

impl Ui<'_> {
    /// A property grid: its [`Ui::prop`]s and [`Ui::prop_group`]s one under another, names in one column and
    /// what edits them in the other.
    #[track_caller]
    pub fn props<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Props, None);
        self.inside(s, build)
    }

    /// A property grid's row: `name`, and what `build` builds to edit it (a [`Ui::drag`], a [`Ui::checkbox`],
    /// a [`Ui::combo`]... with a label of `"##"` and something, since the row names it).
    #[track_caller]
    pub fn prop<R>(&mut self, name: &str, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Prop, Some(name));
        self.set_label(s, shown_part(name));
        self.inside(s, build)
    }

    /// A group of a property grid's rows under a header that closes and opens it, open at first. Returns what
    /// `build` did, if it ran.
    #[track_caller]
    pub fn prop_group<R>(&mut self, name: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.cx.pending_open = true;
        self.fold(Kind::PropGroup, name, build)
    }

    /// A property shown with what edits its type ([`Inspect`]): a number field for a number, a checkbox for a
    /// `bool`, a text field for a `String`, a vector's fields for an array of 2 to 4 numbers.
    #[track_caller]
    pub fn inspect<T: Inspect + ?Sized>(&mut self, name: &str, value: &mut T) -> Response {
        self.prop(name, |ui| value.inspect(ui))
    }
}

/// A type a property grid edits ([`Ui::inspect`]): it builds the field that edits it, in the row.
pub trait Inspect {
    /// Builds what edits the value, with a label of its own left out.
    fn inspect(&mut self, ui: &mut Ui<'_>) -> Response;
}

impl Inspect for f32 {
    #[track_caller]
    fn inspect(&mut self, ui: &mut Ui<'_>) -> Response {
        ui.drag("##value", self, DragSpec::default())
    }
}

impl Inspect for i32 {
    #[track_caller]
    fn inspect(&mut self, ui: &mut Ui<'_>) -> Response {
        ui.drag_int("##value", self, DragSpec::int())
    }
}

impl Inspect for bool {
    #[track_caller]
    fn inspect(&mut self, ui: &mut Ui<'_>) -> Response {
        ui.checkbox("##value", self)
    }
}

impl Inspect for String {
    #[track_caller]
    fn inspect(&mut self, ui: &mut Ui<'_>) -> Response {
        ui.input_text("##value", self)
    }
}

impl Inspect for [f32; 2] {
    #[track_caller]
    fn inspect(&mut self, ui: &mut Ui<'_>) -> Response {
        ui.vec2("##value", self, DragSpec::default())
    }
}

impl Inspect for [f32; 3] {
    #[track_caller]
    fn inspect(&mut self, ui: &mut Ui<'_>) -> Response {
        ui.vec3("##value", self, DragSpec::default())
    }
}

impl Inspect for [f32; 4] {
    #[track_caller]
    fn inspect(&mut self, ui: &mut Ui<'_>) -> Response {
        ui.vec4("##value", self, DragSpec::default())
    }
}
