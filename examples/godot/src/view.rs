//! `SprigView`, a Control that shows a Sprig page and takes its input.

use godot::classes::canvas_item::TextureFilter;
use godot::classes::canvas_item_material::BlendMode;
use godot::classes::control::{FocusMode, MouseFilter};
use godot::classes::notify::ControlNotification;
use godot::classes::{CanvasItemMaterial, Control, IControl, InputEvent, RenderingServer, SubViewport};
use godot::prelude::*;
use sprig::{Input, KeyOutcome, NodeId, Pointer, User};

use crate::input;
use crate::page::Page;

/// Shows an HTML/CSS page drawn by Sprig, sized to the control, and sends it the control's mouse and keyboard
/// input. Input the page doesn't take goes on to the rest of the scene.
#[derive(GodotClass)]
#[class(base = Control)]
pub struct SprigView {
    /// The page: an HTML file, as `res://` or a path.
    #[export(file = "*.html")]
    page: GString,
    /// Draw with Godot's RenderingDevice (on) or Sprig's CPU renderer into an ImageTexture (off).
    #[export]
    gpu: bool,
    /// The view's pixels per CSS pixel.
    #[export]
    zoom: f32,
    /// A SubViewport (a 3D scene, say) the page is drawn over, kept the view's size. Its picture is the page's
    /// backdrop, so `backdrop-filter` blurs it too. It's a frame behind: the view draws before the viewport does.
    #[export]
    scene: Option<Gd<SubViewport>>,
    open: Option<Page>,
    time: f64,
    /// The mouse's last place in CSS pixels, for when it leaves.
    mouse: (f32, f32),
    base: Base<Control>,
}

#[godot_api]
impl IControl for SprigView {
    fn init(base: Base<Control>) -> SprigView {
        SprigView {
            page: GString::new(),
            gpu: true,
            zoom: 1.0,
            scene: None,
            open: None,
            time: 0.0,
            mouse: (0.0, 0.0),
            base,
        }
    }

    fn ready(&mut self) {
        let mut base = self.base_mut();
        base.set_focus_mode(FocusMode::ALL);
        base.set_mouse_filter(MouseFilter::PASS);
        drop(base);
        self.reload();
    }

    fn process(&mut self, delta: f64) {
        self.time += delta;
        let size = self.base().get_size();
        let size = (size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32);
        let (scale, time) = (self.scale(), self.time);
        let scene = self.scene_texture(size);
        let Some(page) = self.open.as_mut() else { return };
        if let Some(gpu) = page.gpu() {
            gpu.scene = scene;
        }
        page.frame(size, scale, time);
        let cursor = input::cursor_shape(page.doc.cursor(User::FIRST));
        let mut base = self.base_mut();
        base.set_default_cursor_shape(cursor);
        base.queue_redraw();
    }

    fn draw(&mut self) {
        let Some(texture) = self.open.as_ref().and_then(Page::texture) else {
            return;
        };
        let size = self.base().get_size();
        let rect = Rect2::new(Vector2::ZERO, size);
        // On the GPU the scene is in the page's texture; the CPU image goes over it.
        let on_gpu = self.open.as_ref().is_some_and(Page::on_gpu);
        if let Some(scene) = self.scene.as_ref().filter(|_| !on_gpu).and_then(|s| s.get_texture()) {
            self.base_mut().draw_texture_rect(&scene, rect, false);
        }
        self.base_mut().draw_texture_rect(&texture, rect, false);
    }

    fn gui_input(&mut self, event: Gd<InputEvent>) {
        let scale = self.scale();
        let Some(page) = self.open.as_mut() else { return };
        if let Ok(m) = event.clone().try_cast::<godot::classes::InputEventMouse>() {
            let p = m.get_position();
            self.mouse = (p.x / scale, p.y / scale);
        }
        let responses = input::forward(&mut page.doc, &event, scale);
        let pressed = event
            .clone()
            .try_cast::<godot::classes::InputEventMouseButton>()
            .is_ok_and(|b| b.is_pressed());
        let mut activated = Vec::new();
        let mut taken = false;
        for r in &responses {
            taken |= r.taken;
            if let KeyOutcome::Activated(node) | KeyOutcome::Submitted(node) = r.outcome {
                activated.push(element_id(&page.doc, node));
            }
        }
        if taken {
            let mut base = self.base_mut();
            if pressed && !base.has_focus() {
                base.grab_focus();
            }
            base.accept_event();
        }
        for id in activated {
            self.base_mut().emit_signal("activated", &[id.to_variant()]);
        }
    }

    fn on_notification(&mut self, what: ControlNotification) {
        let Some(page) = self.open.as_mut() else { return };
        match what {
            ControlNotification::FOCUS_EXIT => {
                page.doc.input(User::FIRST, Input::Blur);
            }
            ControlNotification::MOUSE_EXIT => {
                let (x, y) = self.mouse;
                page.doc.input(User::FIRST, Input::PointerLeave(Pointer::mouse(x, y)));
            }
            _ => {}
        }
    }
}

#[godot_api]
impl SprigView {
    /// A button or link on the page was activated (or Enter submitted a field): its `id`, empty for none.
    #[signal]
    fn activated(id: GString);

    /// Opens `page` again, as it is on disk now.
    #[func]
    pub fn reload(&mut self) {
        self.open = None;
        if self.page.is_empty() {
            return;
        }
        match Page::open(&self.page.to_string(), self.gpu) {
            Ok(page) => {
                // The GPU texture is premultiplied, as Sprig draws; the CPU image has straight alpha.
                let mut material = CanvasItemMaterial::new_gd();
                material.set_blend_mode(if page.on_gpu() {
                    BlendMode::PREMULT_ALPHA
                } else {
                    BlendMode::MIX
                });
                let mut base = self.base_mut();
                base.set_material(&material);
                base.set_texture_filter(TextureFilter::NEAREST);
                drop(base);
                self.open = Some(page);
            }
            Err(e) => godot_error!("SprigView couldn't open {}: {e}", self.page),
        }
    }

    /// Sets the text of the element with this `id`: false when there's none.
    #[func]
    pub fn set_element_text(&mut self, id: GString, text: GString) -> bool {
        let Some(page) = self.open.as_mut() else { return false };
        let Some(node) = page.doc.element_by_id(&id.to_string()) else {
            return false;
        };
        crate::page::set_text(&mut page.doc, node, &text.to_string())
    }

    /// Turns class `class` on or off on the element with this `id`: false when there's none.
    #[func]
    pub fn set_element_class(&mut self, id: GString, class: GString, on: bool) -> bool {
        let Some(page) = self.open.as_mut() else { return false };
        let Some(node) = page.doc.element_by_id(&id.to_string()) else {
            return false;
        };
        page.doc.set_class(node, &class.to_string(), on)
    }

    /// The scene's picture on the RenderingDevice, after making the scene `size` pixels.
    fn scene_texture(&mut self, size: (u32, u32)) -> Option<Rid> {
        let scene = self.scene.as_mut()?;
        let size = Vector2i::new(size.0 as i32, size.1 as i32);
        if scene.get_size() != size {
            scene.set_size(size);
        }
        let rid = scene.get_texture()?.get_rid();
        let rd = RenderingServer::singleton().texture_get_rd_texture(rid);
        rd.is_valid().then_some(rd)
    }

    fn scale(&self) -> f32 {
        if self.zoom.is_finite() && self.zoom > 0.0 {
            self.zoom
        } else {
            1.0
        }
    }
}

/// The `id` attribute of an element, empty when it has none.
fn element_id(doc: &sprig::Document, node: NodeId) -> GString {
    let id = doc
        .tree()
        .get(node)
        .and_then(|n| n.element())
        .and_then(|e| e.id)
        .map(|a| doc.atoms().name(a));
    GString::from(id.unwrap_or(""))
}
