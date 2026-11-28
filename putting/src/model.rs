//! The colors of the scene, measured from the picture itself: the mat
//! ([`Mat`], every frame) and the ball on it ([`BallModel`], every time a
//! ball comes to rest).
//!
//! A pixel is compared to the mat in two ways that light does not move. Its
//! brightness is its length along the mat's color (`gain`: 1 on the mat,
//! less in a shadow, more on something lighter). Its hue is how far it
//! points away from the mat's color (`tan`, the tangent of the angle between
//! the two in RGB), which a shadow or a brighter lamp leaves alone.

use crate::{Frame, Region};

/// Below this gain a pixel is too dark to judge (a deep shadow, a black
/// putter): never the ball.
const DARK: f32 = 0.25;
/// The least hue distance from the mat that stands out.
const MIN_TAN: f32 = 0.15;
/// The least brightness over the mat's that stands out (gain - 1).
const MIN_BRIGHT: f32 = 0.5;
/// How many of the mat's own typical deviations stand out.
const SPREADS: f32 = 6.0;
/// A mat darker than this (RGB length) cannot be measured.
const MIN_MAT: f32 = 24.0;

/// The mat in one frame: its color and how much it varies.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mat {
    rgb: [f32; 3],
    /// `rgb`'s squared length and length.
    sq: f32,
    len: f32,
    /// The hue distance that stands out from this mat.
    tan: f32,
    /// The gain that stands out from this mat.
    bright: f32,
}

/// The ball that came to rest: how it differs from the mat, and the test
/// "this pixel is at least half ball", which holds through motion blur.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BallModel {
    kind: Kind,
    /// How far the ball stands out, in units of the least that would
    /// (1 is barely seen).
    pub(crate) contrast: f32,
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    /// The ball differs in hue: `dir` is the unit direction of its hue away
    /// from the mat, `half` half its distance.
    Hue { dir: [f32; 3], half: f32 },
    /// The ball is lighter than the mat: `half` is the gain halfway.
    Bright { half: f32 },
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn float(p: [u8; 3]) -> [f32; 3] {
    [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])]
}

fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_unstable_by(f32::total_cmp);
    values[values.len() / 2]
}

impl Mat {
    /// The mat of `frame` inside `region`: the color most of a grid of its
    /// pixels have (the mat must fill most of the region). `None` when the
    /// picture is too dark.
    pub(crate) fn measure(frame: &Frame<'_>, region: Region) -> Option<Self> {
        let step = (region.width().min(region.height()) / 60).max(1) as usize;
        let grid = || {
            (region.top..region.bottom)
                .step_by(step)
                .flat_map(move |y| {
                    (region.left..region.right)
                        .step_by(step)
                        .map(move |x| (x, y))
                })
        };
        let mut hist = [[0u32; 256]; 3];
        let mut count = 0u32;
        for (x, y) in grid() {
            let p = frame.pixel(x, y);
            for c in 0..3 {
                hist[c][usize::from(p[c])] += 1;
            }
            count += 1;
        }
        if count == 0 {
            return None;
        }
        let mut rgb = [0.0f32; 3];
        for c in 0..3 {
            let mut seen = 0;
            for (value, n) in hist[c].iter().enumerate() {
                seen += n;
                if seen * 2 >= count {
                    rgb[c] = value as f32;
                    break;
                }
            }
        }
        let sq = dot(rgb, rgb);
        let len = sq.sqrt();
        if len < MIN_MAT {
            return None;
        }
        let mut mat = Self {
            rgb,
            sq,
            len,
            tan: MIN_TAN,
            bright: 1.0 + MIN_BRIGHT,
        };
        let mut tans = Vec::with_capacity(count as usize);
        let mut gains = Vec::with_capacity(count as usize);
        for (x, y) in grid() {
            let (gain, off) = mat.split(float(frame.pixel(x, y)));
            if gain >= DARK {
                tans.push(dot(off, off).sqrt() / (gain * len));
                gains.push((gain - 1.0).abs());
            }
        }
        mat.tan = MIN_TAN.max(SPREADS * median(&mut tans));
        mat.bright = 1.0 + MIN_BRIGHT.max(SPREADS * median(&mut gains));
        Some(mat)
    }

    /// A pixel as its gain along the mat's color and what is left over.
    fn split(&self, p: [f32; 3]) -> (f32, [f32; 3]) {
        let gain = dot(p, self.rgb) / self.sq;
        (
            gain,
            [
                p[0] - gain * self.rgb[0],
                p[1] - gain * self.rgb[1],
                p[2] - gain * self.rgb[2],
            ],
        )
    }

    /// Whether a pixel is the ball: with a `model`, at least half that
    /// ball; without one, anything that stands out from the mat.
    pub(crate) fn is_ball(&self, p: [u8; 3], model: Option<&BallModel>) -> bool {
        let (gain, off) = self.split(float(p));
        if gain < DARK {
            return false;
        }
        match model.map(|m| m.kind) {
            None => {
                let reach = self.tan * gain * self.len;
                dot(off, off) > reach * reach || gain > self.bright
            }
            Some(Kind::Hue { dir, half }) => dot(off, dir) >= half * gain * self.len,
            Some(Kind::Bright { half }) => gain >= half,
        }
    }

    /// The ball whose pixels are `pixels`, or `None` when they do not stand
    /// out from the mat.
    pub(crate) fn learn(&self, pixels: impl Iterator<Item = [u8; 3]>) -> Option<BallModel> {
        let mut hue = [0.0f32; 3];
        let mut gains = 0.0f32;
        let mut count = 0.0f32;
        for p in pixels {
            let (gain, off) = self.split(float(p));
            if gain >= DARK {
                let scale = 1.0 / (gain * self.len);
                hue = [
                    hue[0] + off[0] * scale,
                    hue[1] + off[1] * scale,
                    hue[2] + off[2] * scale,
                ];
                gains += gain;
                count += 1.0;
            }
        }
        if count == 0.0 {
            return None;
        }
        let hue = [hue[0] / count, hue[1] / count, hue[2] / count];
        let tan = dot(hue, hue).sqrt();
        let gain = gains / count;
        let by_hue = tan / self.tan;
        let by_bright = (gain - 1.0) / (self.bright - 1.0);
        let contrast = by_hue.max(by_bright);
        if contrast < 1.0 {
            return None;
        }
        // Halfway from the mat to the ball, but never inside the mat's own
        // variation.
        let kind = if by_hue >= by_bright {
            let dir = [hue[0] / tan, hue[1] / tan, hue[2] / tan];
            Kind::Hue {
                dir,
                half: (0.5 * tan).max(0.75 * self.tan),
            }
        } else {
            let least = 1.0 + 0.75 * (self.bright - 1.0);
            Kind::Bright {
                half: (1.0 + 0.5 * (gain - 1.0)).max(least),
            }
        };
        Some(BallModel { kind, contrast })
    }
}
