//! The split-flap clock.
//!
//! The numerals are drawn as outlines rather than set in a font, so a falling flap can be
//! foreshortened the way a real one is, and they look the same on every system.

use std::{
    f32::consts::PI,
    sync::LazyLock,
    time::{Duration, Instant},
};

use gpui_kit::{
    Bounds, ContentMask, Context, Corners, FillOptions, FillRule, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, PathBuilder, PathStyle, Pixels, Point, Render, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, black, canvas, div,
    fill, point, px, size,
};
use tiny_skia_path::{Path, PathBuilder as Outline, PathSegment, Stroke};

use crate::theme::Tokens;

const FLIP: Duration = Duration::from_millis(380);

// Proportions, as fractions of a flap's height.
const FLAP_WIDTH: f32 = 0.66;
const GAP: f32 = 0.045;
const COLON_WIDTH: f32 = 0.24;
const PLUS_WIDTH: f32 = 0.36;
const NUMERAL_HEIGHT: f32 = 0.68;
const RADIUS: f32 = 0.055;

pub struct FlipClock {
    text: String,
    /// What each place showed before it last changed, and when it did.
    flips: Vec<Option<(char, Instant)>>,
    tokens: Tokens,
}

impl FlipClock {
    pub fn new(tokens: Tokens) -> Self {
        Self {
            text: String::new(),
            flips: Vec::new(),
            tokens,
        }
    }

    /// Show `text`, made of digits and colons, flipping the places that differ.
    pub fn show(&mut self, text: String, tokens: Tokens, cx: &mut Context<Self>) {
        self.tokens = tokens;
        if text != self.text {
            let at = Instant::now();
            self.flips = if text.len() == self.text.len() {
                let old = self.text.chars().zip(&self.flips);
                text.chars()
                    .zip(old)
                    .map(|(new, (old, flip))| if new == old { *flip } else { Some((old, at)) })
                    .collect()
            } else {
                // First shown, or hours came or went: there is nothing to flip from.
                vec![None; text.len()]
            };
            self.text = text;
        }
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Width over height when showing `text`, for giving the clock no more room than it fills.
    pub fn aspect_ratio(text: &str) -> f32 {
        relative_width(text.bytes().map(char::from))
    }
}

impl Render for FlipClock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let still = cx.reduce_motion();
        let mut moving = false;
        let places: Vec<Place> = self
            .text
            .chars()
            .zip(&self.flips)
            .map(|(now, flip)| {
                let falling = flip
                    .filter(|_| !still)
                    .map(|(old, at)| (old, at.elapsed().as_secs_f32() / FLIP.as_secs_f32()))
                    .filter(|(_, t)| *t < 1.);
                moving |= falling.is_some();
                Place { now, falling }
            })
            .collect();
        if moving {
            window.request_animation_frame();
        }
        let tokens = self.tokens;
        div()
            .id("clock")
            .test_support()
            .role(Role::Timer)
            .aria_label(self.text.clone())
            .size_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| paint(&places, bounds, tokens, window),
                )
                .size_full(),
            )
    }
}

struct Place {
    now: char,
    /// The character being replaced and how far through its fall it is, from 0 to 1.
    falling: Option<(char, f32)>,
}

fn relative_cell(character: char) -> f32 {
    match character {
        ':' => COLON_WIDTH,
        '+' => PLUS_WIDTH,
        _ => FLAP_WIDTH,
    }
}

/// The width of `places` as a fraction of the flap height.
fn relative_width(places: impl ExactSizeIterator<Item = char>) -> f32 {
    let gaps = GAP * places.len().saturating_sub(1) as f32;
    gaps + places.map(relative_cell).sum::<f32>()
}

fn paint(places: &[Place], bounds: Bounds<Pixels>, tokens: Tokens, window: &mut Window) {
    if places.is_empty() {
        return;
    }
    let width = relative_width(places.iter().map(|p| p.now));
    let height = f32::from(bounds.size.height).min(f32::from(bounds.size.width) / width);
    let center = bounds.center();
    let mut x = center.x - px(width * height / 2.);
    let y = center.y - px(height / 2.);
    for place in places {
        let relative = relative_cell(place.now);
        let cell = Bounds::new(point(x, y), size(px(relative * height), px(height)));
        match place.now {
            ':' => paint_colon(cell, tokens.ink, window),
            '+' => paint_plus(cell, tokens.ink, window),
            _ => paint_flaps(place, cell, tokens, window),
        }
        x += cell.size.width + px(GAP * height);
    }
}

/// Two squares, one beside each flap.
fn paint_colon(cell: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let side = cell.size.height * 0.1;
    for at in [0.3, 0.7] {
        let center = point(cell.center().x, cell.origin.y + cell.size.height * at);
        let origin = center - point(side / 2., side / 2.);
        window.paint_quad(fill(Bounds::new(origin, size(side, side)), color));
    }
}

/// The sign in front of overtime: two bars as thick as the colon's squares, beside the flaps.
fn paint_plus(cell: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let thick = cell.size.height * 0.1;
    let reach = cell.size.width;
    let center = cell.center();
    for bar in [size(reach, thick), size(thick, reach)] {
        let origin = center - point(bar.width / 2., bar.height / 2.);
        window.paint_quad(fill(Bounds::new(origin, bar), color));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Half {
    Top,
    Bottom,
}

fn paint_flaps(place: &Place, cell: Bounds<Pixels>, tokens: Tokens, window: &mut Window) {
    let Some((old, t)) = place.falling else {
        paint_half(place.now, Half::Top, 1., 0., cell, tokens, window);
        paint_half(place.now, Half::Bottom, 1., 0., cell, tokens, window);
        return;
    };
    // It starts slowly and gathers speed, as a falling thing does.
    let turn = (PI * t.powf(1.5)).cos();
    paint_half(place.now, Half::Top, 1., 0., cell, tokens, window);
    paint_half(old, Half::Bottom, 1., 0., cell, tokens, window);
    let shade = (1. - turn.abs()) * 0.45;
    if turn > 0. {
        paint_half(old, Half::Top, turn, shade, cell, tokens, window);
    } else {
        paint_half(place.now, Half::Bottom, -turn, shade, cell, tokens, window);
    }
}

/// Draw half a flap, squashed towards the hinge to `scale` of its height.
fn paint_half(
    character: char,
    half: Half,
    scale: f32,
    shade: f32,
    cell: Bounds<Pixels>,
    tokens: Tokens,
    window: &mut Window,
) {
    let full = cell.size.height;
    let hinge = cell.center().y;
    // The hairline between the two halves.
    // On a small clock it would cut the numerals in two, and the halves' shades are enough.
    let gap = if full < px(40.) {
        px(0.)
    } else {
        (full * 0.006).max(px(0.5))
    };
    let reach = (full / 2. - gap) * scale;
    if reach < px(0.5) {
        return;
    }
    let radius = (full * RADIUS).min(reach);
    let (top, color, corners) = match half {
        Half::Top => (
            hinge - gap - reach,
            tokens.flap,
            Corners {
                top_left: radius,
                top_right: radius,
                ..Default::default()
            },
        ),
        Half::Bottom => (
            hinge + gap,
            tokens.flap_low,
            Corners {
                bottom_left: radius,
                bottom_right: radius,
                ..Default::default()
            },
        ),
    };
    let flap = Bounds::new(point(cell.origin.x, top), size(cell.size.width, reach));
    window.paint_quad(fill(flap, color).corner_radii(corners));
    window.with_content_mask(Some(ContentMask { bounds: flap }), |window| {
        if let Some(path) = numeral(character, cell, scale) {
            window.paint_path(path, tokens.numeral);
        }
    });
    if shade > 0. {
        window.paint_quad(fill(flap, black().opacity(shade)).corner_radii(corners));
    }
}

/// The outline of a digit centred in `cell`, squashed vertically about the hinge.
fn numeral(character: char, cell: Bounds<Pixels>, squash: f32) -> Option<gpui_kit::Path> {
    let outline = NUMERALS[character.to_digit(10)? as usize].as_ref()?;
    let scale = f32::from(cell.size.height) * NUMERAL_HEIGHT / HEIGHT;
    let center = cell.center();
    let place = |p: tiny_skia_path::Point| -> Point<Pixels> {
        point(
            center.x + px((p.x - WIDTH / 2.) * scale),
            center.y + px((p.y - HEIGHT / 2.) * scale * squash),
        )
    };
    let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }));
    for segment in outline.segments() {
        match segment {
            PathSegment::MoveTo(p) => path.move_to(place(p)),
            PathSegment::LineTo(p) => path.line_to(place(p)),
            PathSegment::QuadTo(c, p) => path.curve_to(place(p), place(c)),
            PathSegment::CubicTo(a, b, p) => path.cubic_bezier_to(place(p), place(a), place(b)),
            PathSegment::Close => path.close(),
        }
    }
    path.build().ok()
}

// The numerals, as the centre line of a heavy stroke in a box this size.
const WIDTH: f32 = 100.;
const HEIGHT: f32 = 150.;
const WEIGHT: f32 = 22.;

static NUMERALS: LazyLock<[Option<Path>; 10]> = LazyLock::new(|| {
    std::array::from_fn(|digit| {
        let mut pen = Pen(Outline::new());
        pen.draw(digit);
        let stroke = Stroke {
            width: WEIGHT,
            miter_limit: 6.,
            ..Default::default()
        };
        // A resolution high enough for a projector.
        pen.0.finish()?.stroke(&stroke, 8.)
    })
});

struct Pen(Outline);

impl Pen {
    fn draw(&mut self, digit: usize) {
        // The stroke's centre line runs this far inside the box.
        const L: f32 = 11.;
        const R: f32 = 89.;
        const T: f32 = 11.;
        const B: f32 = 139.;
        let p = &mut self.0;
        match digit {
            0 => {
                p.move_to(L, 50.);
                self.arc((L, 50.), (50., T), Corner::VerticalFirst);
                self.arc((50., T), (R, 50.), Corner::HorizontalFirst);
                self.0.line_to(R, 100.);
                self.arc((R, 100.), (50., B), Corner::VerticalFirst);
                self.arc((50., B), (L, 100.), Corner::HorizontalFirst);
                self.0.close();
            }
            1 => {
                p.move_to(20., 40.);
                p.line_to(58., 14.);
                p.move_to(58., 0.);
                p.line_to(58., 150.);
            }
            2 => {
                p.move_to(L + 1., 50.);
                self.arc((L + 1., 50.), (50., T), Corner::VerticalFirst);
                self.arc((50., T), (R - 1., 48.), Corner::HorizontalFirst);
                self.0.cubic_to(R - 1., 82., 46., 100., 20., B);
                self.0.line_to(94., B);
            }
            3 => {
                p.move_to(L + 3., 42.);
                self.arc((L + 3., 42.), (49., T), Corner::VerticalFirst);
                self.arc((49., T), (R - 4., 42.), Corner::HorizontalFirst);
                self.arc((R - 4., 42.), (50., 72.), Corner::VerticalFirst);
                self.0.line_to(40., 72.);
                self.0.move_to(50., 72.);
                self.arc((50., 72.), (R, 105.), Corner::HorizontalFirst);
                self.arc((R, 105.), (49., B), Corner::VerticalFirst);
                self.arc((49., B), (L, 106.), Corner::HorizontalFirst);
            }
            4 => {
                p.move_to(98., 112.);
                p.line_to(16., 112.);
                p.line_to(58.4, 4.);
                p.move_to(70., 62.);
                p.line_to(70., 150.);
            }
            5 => {
                p.move_to(86., T);
                p.line_to(23., T);
                p.line_to(23., 74.);
                p.move_to(23., 63.);
                p.line_to(49., 63.);
                self.arc((49., 63.), (R, 101.), Corner::HorizontalFirst);
                self.arc((R, 101.), (49., B), Corner::VerticalFirst);
                self.arc((49., B), (L, 108.), Corner::HorizontalFirst);
            }
            6 => self.six(|x, y| (x, y)),
            7 => {
                p.move_to(6., T);
                p.line_to(84., T);
                p.line_to(37., 146.5);
            }
            8 => {
                // The two share the stroke where they meet, so neither bulges into the other.
                self.ring((50., 40.5), (34., 29.5));
                self.ring((50., 104.5), (39., 34.5));
            }
            // A six, turned upside down.
            _ => self.six(|x, y| (WIDTH - x, HEIGHT - y)),
        }
    }

    /// A ring with a straight stem leaning into it.
    fn six(&mut self, at: impl Fn(f32, f32) -> (f32, f32)) {
        let (center, radii) = (at(50., 99.), (39., 40.));
        self.ring(center, radii);
        let (from, to) = (at(59., 5.5), at(17., 78.));
        self.0.move_to(from.0, from.1);
        self.0.line_to(to.0, to.1);
    }

    fn ring(&mut self, (x, y): (f32, f32), (rx, ry): (f32, f32)) {
        self.0.move_to(x - rx, y);
        self.arc((x - rx, y), (x, y - ry), Corner::VerticalFirst);
        self.arc((x, y - ry), (x + rx, y), Corner::HorizontalFirst);
        self.arc((x + rx, y), (x, y + ry), Corner::VerticalFirst);
        self.arc((x, y + ry), (x - rx, y), Corner::HorizontalFirst);
        self.0.close();
    }

    /// A quarter of an ellipse from the current point.
    fn arc(&mut self, from: (f32, f32), to: (f32, f32), corner: Corner) {
        const K: f32 = 0.5523;
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        match corner {
            Corner::VerticalFirst => {
                self.0
                    .cubic_to(from.0, from.1 + dy * K, to.0 - dx * K, to.1, to.0, to.1)
            }
            Corner::HorizontalFirst => {
                self.0
                    .cubic_to(from.0 + dx * K, from.1, to.0, to.1 - dy * K, to.0, to.1)
            }
        }
    }
}

/// Which way a quarter ellipse sets off.
enum Corner {
    VerticalFirst,
    HorizontalFirst,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_numeral_has_an_outline_inside_its_box() {
        for (digit, outline) in NUMERALS.iter().enumerate() {
            let b = outline.as_ref().expect("an outline").bounds();
            assert!(
                b.left() >= -2. && b.right() <= WIDTH + 2.,
                "{digit} is too wide: {b:?}"
            );
            assert!(
                b.top() >= -4. && b.bottom() <= HEIGHT + 4.,
                "{digit} is too tall: {b:?}"
            );
        }
    }
}
