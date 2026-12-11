//! What the window tells the page, taken out of the system's events so it can go to another thread: keys named as
//! a browser names them, the input method's composition, and files dragged over the window or dropped on it.

use std::path::PathBuf;
use std::time::Instant;

use sprig_document::{Button, ScreenDensity};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState as Press, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey, SmolStr};
use winit::window::Window;

use crate::density;

/// Files the system drags over the window, or dropped on it, not yet told to the page in full.
#[derive(Debug, Default)]
pub(crate) struct FileDrag {
    pub(crate) hovered: Vec<PathBuf>,
    /// Whether the page was told of the hovered files.
    pub(crate) told: bool,
    pub(crate) dropped: Vec<PathBuf>,
    pub(crate) dropped_at: Option<Instant>,
}

/// What the window tells the page, taken out of the system's events so it can go to another thread.
#[derive(Clone, Debug)]
pub(crate) enum Input {
    /// The window's inner size in device pixels, device pixels per CSS pixel, and the screen's density.
    Resized {
        size: (u32, u32),
        scale: f32,
        density: ScreenDensity,
    },
    /// The window moved, maybe to another screen: that screen's density.
    Density(ScreenDensity),
    Modifiers(ModifiersState),
    /// A key, named as a browser names it: `key` for what it means on the layout, `code` for where it is.
    Key {
        key: String,
        code: String,
        /// What it types, if anything.
        text: Option<SmolStr>,
        down: bool,
        repeat: bool,
    },
    Wheel(MouseScrollDelta),
    /// The mouse, in window pixels, or `None` when it left the window.
    Cursor(Option<(f32, f32)>),
    /// A mouse button going down or up.
    Button {
        button: Button,
        down: bool,
    },
    /// A finger on a touch screen, in window pixels, and how hard it presses (0 to 1) if the system knows.
    Touch {
        id: u64,
        phase: TouchPhase,
        at: (f32, f32),
        force: Option<f32>,
    },
    /// A touchpad's gesture, in window pixels: a pan, a pinch's scale, a rotation clockwise in degrees.
    Gesture {
        pan: (f32, f32),
        scale: f32,
        rotation: f32,
    },
    /// An input method's composition so far, and the bytes of it its cursor selects.
    Preedit(String, Option<(usize, usize)>),
    /// What an input method committed.
    Commit(String),
    /// The window lost the keyboard: presses let go unclicked.
    Blur,
    /// One of the files being dragged over the window (the system tells them one by one).
    HoveredFile(PathBuf),
    /// One of the files dropped on the window.
    DroppedFile(PathBuf),
    /// The files being dragged over the window left it.
    FileDragLeft,
    /// The system wants the window drawn again.
    Redraw,
}

impl Input {
    /// What `event` tells the page, if anything.
    pub(crate) fn of(event: &WindowEvent, window: &Window) -> Option<Input> {
        let resized = |size: PhysicalSize<u32>, scale: f64| Input::Resized {
            size: (size.width.max(1), size.height.max(1)),
            scale: scale as f32,
            density: density::of_window(window),
        };
        let gesture = |pan: (f32, f32), scale: f32, rotation: f32| Input::Gesture { pan, scale, rotation };
        Some(match event {
            WindowEvent::Resized(size) => resized(*size, window.scale_factor()),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => resized(window.inner_size(), *scale_factor),
            WindowEvent::Moved(_) => Input::Density(density::of_window(window)),
            WindowEvent::ModifiersChanged(m) => Input::Modifiers(m.state()),
            WindowEvent::KeyboardInput { event, .. } => Input::Key {
                key: key_name(&event.logical_key),
                code: code_name(event.physical_key),
                text: event.text.clone(),
                down: event.state == Press::Pressed,
                repeat: event.repeat,
            },
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => Input::Preedit(text.clone(), *cursor),
            WindowEvent::Ime(Ime::Commit(text)) => Input::Commit(text.clone()),
            WindowEvent::Ime(Ime::Disabled) => Input::Preedit(String::new(), None),
            WindowEvent::MouseWheel { delta, .. } => Input::Wheel(*delta),
            WindowEvent::CursorMoved { position, .. } => Input::Cursor(Some((position.x as f32, position.y as f32))),
            WindowEvent::CursorLeft { .. } => Input::Cursor(None),
            WindowEvent::MouseInput { state, button, .. } => Input::Button {
                button: match button {
                    MouseButton::Left => Button::Primary,
                    MouseButton::Right => Button::Secondary,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Back => Button::Back,
                    MouseButton::Forward => Button::Forward,
                    MouseButton::Other(_) => return None,
                },
                down: *state == Press::Pressed,
            },
            WindowEvent::Touch(t) => Input::Touch {
                id: t.id,
                phase: t.phase,
                at: (t.location.x as f32, t.location.y as f32),
                force: t.force.map(|f| f.normalized().clamp(0.0, 1.0) as f32),
            },
            WindowEvent::PinchGesture { delta, .. } if delta.is_finite() => {
                gesture((0.0, 0.0), 1.0 + *delta as f32, 0.0)
            }
            // The system's rotations are counterclockwise; the page's, clockwise.
            WindowEvent::RotationGesture { delta, .. } => gesture((0.0, 0.0), 1.0, -*delta),
            WindowEvent::PanGesture { delta, .. } => gesture((delta.x, delta.y), 1.0, 0.0),
            WindowEvent::Focused(false) => Input::Blur,
            WindowEvent::HoveredFile(path) => Input::HoveredFile(path.clone()),
            WindowEvent::DroppedFile(path) => Input::DroppedFile(path.clone()),
            WindowEvent::HoveredFileCancelled => Input::FileDragLeft,
            WindowEvent::RedrawRequested => Input::Redraw,
            _ => return None,
        })
    }
}

/// A key's meaning as a browser's `KeyboardEvent.key` names it.
fn key_name(key: &Key) -> String {
    match key {
        Key::Named(NamedKey::Space) => " ".to_owned(),
        Key::Named(NamedKey::Super | NamedKey::Meta) => "Meta".to_owned(),
        // The system's names are the web's.
        Key::Named(named) => format!("{named:?}"),
        Key::Character(c) => c.to_string(),
        Key::Dead(_) => "Dead".to_owned(),
        Key::Unidentified(_) => "Unidentified".to_owned(),
    }
}

/// Where a key is, as a browser's `KeyboardEvent.code` names it.
fn code_name(key: PhysicalKey) -> String {
    match key {
        PhysicalKey::Code(KeyCode::SuperLeft) => "MetaLeft".to_owned(),
        PhysicalKey::Code(KeyCode::SuperRight) => "MetaRight".to_owned(),
        PhysicalKey::Code(code) => format!("{code:?}"),
        PhysicalKey::Unidentified(_) => String::new(),
    }
}
