//! How big a CSS pixel is on the screen: what a host measures, guesses or doesn't know, and the input distances
//! (how far a press moves before it drags, say) that are lengths on the glass rather than pixels.

use crate::Document;

/// How sure a [`ScreenDensity`] is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DensitySource {
    /// Nothing told the document: it takes [`ScreenDensity::CSS_INCH`], CSS's own inch.
    #[default]
    Unknown,
    /// An estimate: from the kind of device and its scale, a browser's pixel ratio, a model with no table entry.
    Guessed,
    /// From the screen's own report of its size (a monitor's EDID, the system's display size, a model table).
    Measured,
}

impl DensitySource {
    pub fn name(self) -> &'static str {
        match self {
            DensitySource::Unknown => "unknown",
            DensitySource::Guessed => "guessed",
            DensitySource::Measured => "measured",
        }
    }
}

/// How many CSS pixels make an inch on the glass of the screen a document is shown on, and how sure that is.
/// It's always something to go by: unknown is CSS's inch of 96 pixels, what the scale a system picks aims at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenDensity {
    pub css_px_per_inch: f32,
    pub source: DensitySource,
}

impl Default for ScreenDensity {
    fn default() -> ScreenDensity {
        ScreenDensity::UNKNOWN
    }
}

impl ScreenDensity {
    /// CSS's inch, in CSS pixels.
    pub const CSS_INCH: f32 = 96.0;
    /// What a document takes when nothing told it.
    pub const UNKNOWN: ScreenDensity = ScreenDensity {
        css_px_per_inch: ScreenDensity::CSS_INCH,
        source: DensitySource::Unknown,
    };
    /// The fewest and most CSS pixels an inch a screen is believed to have; outside them a report is wrong.
    pub const RANGE: (f32, f32) = (30.0, 800.0);

    /// A guess of `css_px_per_inch`, or [`ScreenDensity::UNKNOWN`] when it's no number to go by.
    pub fn guessed(css_px_per_inch: f32) -> ScreenDensity {
        ScreenDensity::checked(css_px_per_inch, DensitySource::Guessed).unwrap_or(ScreenDensity::UNKNOWN)
    }

    /// A measured density: `device_px_per_inch` device pixels an inch, at `scale` device pixels a CSS pixel.
    /// `None` when that's out of [`ScreenDensity::RANGE`].
    pub fn measured(device_px_per_inch: f32, scale: f32) -> Option<ScreenDensity> {
        if scale.is_nan() || scale <= 0.0 {
            return None;
        }
        ScreenDensity::checked(device_px_per_inch / scale, DensitySource::Measured)
    }

    /// A screen `size` device pixels across and down, `mm` millimeters on the glass, shown at `scale` device
    /// pixels a CSS pixel: measured, or `None` when the two don't agree (sizes of nothing, a shape that isn't the
    /// pixels' shape: a report that's wrong). A screen turned on its side is taken as it's turned.
    pub fn of_size(size: (u32, u32), mm: (f32, f32), scale: f32) -> Option<ScreenDensity> {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (mut mw, mut mh) = mm;
        if [w, h, mw, mh].iter().any(|v| v.is_nan() || *v <= 0.0) {
            return None;
        }
        if (w > h) != (mw > mh) {
            std::mem::swap(&mut mw, &mut mh);
        }
        let (across, down) = (w / (mw / 25.4), h / (mh / 25.4));
        if (across / down - 1.0).abs() > 0.15 {
            return None;
        }
        ScreenDensity::measured((across + down) / 2.0, scale)
    }

    fn checked(css_px_per_inch: f32, source: DensitySource) -> Option<ScreenDensity> {
        (css_px_per_inch >= ScreenDensity::RANGE.0 && css_px_per_inch <= ScreenDensity::RANGE.1).then_some(
            ScreenDensity {
                css_px_per_inch,
                source,
            },
        )
    }

    /// `inches` on the glass, in CSS pixels.
    pub fn px(self, inches: f32) -> f32 {
        inches * self.css_px_per_inch
    }
}

/// How far, in inches on the glass, input moves before it means something else. Pixels would be a different
/// length on every screen: a phone's are a fraction of a monitor's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputDistances {
    /// How far a mouse or pen moves while pressing a draggable element before it drags it.
    pub drag: f32,
    /// How far a finger moves before it drags (scrolls, say) rather than taps.
    pub touch_slop: f32,
    /// How near a click lands to the last for them to count together (a double click), and how far a press
    /// moves before it selects text.
    pub multi_click: f32,
}

impl Default for InputDistances {
    /// What they were in pixels, on a screen of CSS's inch: 4, 8 and 4 pixels.
    fn default() -> InputDistances {
        InputDistances {
            drag: 4.0 / ScreenDensity::CSS_INCH,
            touch_slop: 8.0 / ScreenDensity::CSS_INCH,
            multi_click: 4.0 / ScreenDensity::CSS_INCH,
        }
    }
}

/// The screen's density, the input distances, and those distances in CSS pixels on it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Density {
    pub screen: ScreenDensity,
    pub distances: InputDistances,
    pub drag_px: f32,
    pub slop_px: f32,
    pub multi_click_px: f32,
}

impl Default for Density {
    fn default() -> Density {
        Density::of(ScreenDensity::UNKNOWN, InputDistances::default())
    }
}

impl Density {
    fn of(screen: ScreenDensity, distances: InputDistances) -> Density {
        Density {
            screen,
            distances,
            drag_px: screen.px(distances.drag),
            slop_px: screen.px(distances.touch_slop),
            multi_click_px: screen.px(distances.multi_click),
        }
    }
}

/// The screen's size in millimeters from a monitor's EDID, as its first detailed timing gives it, or else in
/// whole centimeters; `None` when it's not an EDID or says no size (a projector's).
pub fn edid_size_mm(edid: &[u8]) -> Option<(f32, f32)> {
    if edid.len() < 128 || edid[..8] != [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00] {
        return None;
    }
    let d = &edid[54..72];
    // A detailed timing (not a display descriptor, whose pixel clock is zero); some put the aspect ratio in its
    // size (16 by 9 "millimeters"), which no screen is.
    if d[0] != 0 || d[1] != 0 {
        let w = u16::from(d[12]) | (u16::from(d[14] >> 4) << 8);
        let h = u16::from(d[13]) | (u16::from(d[14] & 0x0f) << 8);
        if w >= 40 && h >= 20 {
            return Some((f32::from(w), f32::from(h)));
        }
    }
    let (w, h) = (edid[21], edid[22]);
    (w > 0 && h > 0).then(|| (f32::from(w) * 10.0, f32::from(h) * 10.0))
}

impl Document {
    /// Tells the document how big a CSS pixel is on the screen it's shown on (a host does, when it opens and
    /// whenever the window moves to another screen or its scale changes). Input distances follow it.
    pub fn set_screen_density(&mut self, screen: ScreenDensity) {
        if self.density.screen != screen {
            self.density = Density::of(screen, self.density.distances);
        }
    }

    /// How big a CSS pixel is on the screen, as the host said: [`ScreenDensity::UNKNOWN`] until it does.
    pub fn screen_density(&self) -> ScreenDensity {
        self.density.screen
    }

    /// `inches` on the glass of the screen, in CSS pixels, as near as the screen's density is known.
    pub fn inches(&self, inches: f32) -> f32 {
        self.density.screen.px(inches)
    }

    /// Sets how far input moves before it means something else (see [`InputDistances`]).
    pub fn set_input_distances(&mut self, distances: InputDistances) {
        self.density = Density::of(self.density.screen, distances);
    }

    pub fn input_distances(&self) -> InputDistances {
        self.density.distances
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edid(dtd_mm: (u16, u16), cm: (u8, u8)) -> Vec<u8> {
        let mut e = vec![0u8; 128];
        e[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        (e[21], e[22]) = cm;
        (e[54], e[55]) = (0x02, 0x3a);
        e[66] = dtd_mm.0 as u8;
        e[67] = dtd_mm.1 as u8;
        e[68] = (((dtd_mm.0 >> 8) as u8) << 4) | (dtd_mm.1 >> 8) as u8;
        e
    }

    #[test]
    fn an_edid_says_its_size() {
        assert_eq!(edid_size_mm(&edid((597, 336), (60, 34))), Some((597.0, 336.0)));
        // An aspect ratio where the millimeters go: the centimeters then.
        assert_eq!(edid_size_mm(&edid((16, 9), (60, 34))), Some((600.0, 340.0)));
        // A projector's: no size at all.
        assert_eq!(edid_size_mm(&edid((0, 0), (0, 0))), None);
        assert_eq!(edid_size_mm(&[0u8; 128]), None);
        assert_eq!(edid_size_mm(&edid((597, 336), (60, 34))[..100]), None);
    }

    #[test]
    fn a_size_and_its_pixels_make_a_density() {
        // A 27-inch 4K monitor at 150%: 163 device pixels an inch, 109 CSS pixels.
        let d = ScreenDensity::of_size((3840, 2160), (597.0, 336.0), 1.5).unwrap();
        assert_eq!(d.source, DensitySource::Measured);
        assert!((d.css_px_per_inch - 108.9).abs() < 0.5, "{d:?}");
        // Turned on its side, the same.
        let turned = ScreenDensity::of_size((2160, 3840), (597.0, 336.0), 1.5).unwrap();
        assert!((turned.css_px_per_inch - d.css_px_per_inch).abs() < 0.01);
        // A shape that isn't the pixels', or nothing at all, is a wrong report.
        assert_eq!(ScreenDensity::of_size((3840, 2160), (597.0, 597.0), 1.0), None);
        assert_eq!(ScreenDensity::of_size((3840, 2160), (0.0, 0.0), 1.0), None);
        assert_eq!(ScreenDensity::of_size((3840, 2160), (5.0, 2.8), 1.0), None);
        assert_eq!(ScreenDensity::guessed(f32::NAN), ScreenDensity::UNKNOWN);
    }

    #[test]
    fn input_distances_are_lengths_on_the_glass() {
        let mut doc = Document::new();
        assert_eq!(doc.screen_density(), ScreenDensity::UNKNOWN);
        assert_eq!(doc.inches(1.0), 96.0);
        assert_eq!(doc.density.drag_px, 4.0);
        // A phone's: 150 CSS pixels an inch, so a drag goes further in pixels.
        doc.set_screen_density(ScreenDensity::measured(450.0, 3.0).unwrap());
        assert_eq!(doc.density.drag_px, 6.25);
        assert_eq!(doc.density.slop_px, 12.5);
        doc.set_input_distances(InputDistances {
            drag: 0.15,
            ..InputDistances::default()
        });
        assert!((doc.density.drag_px - 22.5).abs() < 1e-4);
        assert_eq!(doc.inches(0.15), doc.density.drag_px);
    }
}
