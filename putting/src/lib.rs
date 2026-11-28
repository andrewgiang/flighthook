//! Webcam putting for flighthook (alpha): finds a golf ball in the frames of
//! a camera that looks down at a putting mat, and measures each putt.
//!
//! Nothing here is set up by hand. The [`Tracker`] measures the mat's color
//! from every frame, takes a round thing that stands out from it and lies
//! still as the ball, and learns that ball's color on the spot, every time a
//! ball comes to rest. So a change of light, of ball or of mat needs no new
//! calibration. The scale comes from the ball's own size.
//!
//! - [`Frame`]: one RGB picture and its capture time.
//! - [`Tracker`]: frames in, [`Event`]s out: a ball at rest arms it, the ball
//!   leaving its spot is a [`Putt`] (ball speed and launch direction) or a
//!   [`Misread`].
//! - [`Settings`]: the aim line, and optional overrides (scale, region).
//! - `synth` (tests and feature `testing`): renders a ball on a mat.
//!
//! - [`config`] (feature `config`): the card's settings.
//! - [`driver`] (feature `driver`): the tracker on a camera as a flightrelay
//!   launch monitor driver, which sends each putt as a shot.
//!
//! Without features the crate has no camera and no dependencies: its host
//! decodes the frames.

mod blob;
#[cfg(feature = "config")]
pub mod config;
#[cfg(feature = "driver")]
pub mod driver;
mod model;
#[cfg(any(test, feature = "testing"))]
pub mod synth;
mod tracker;

pub use tracker::{Aim, Ball, Event, Misread, Putt, Settings, Tracker};

/// A golf ball's radius in millimeters (the smallest ball the rules allow).
pub const BALL_RADIUS_MM: f64 = 21.335;

/// One picture: packed RGB, 8 bits per channel, rows from the top.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// When the frame was captured, in nanoseconds on any steady clock.
    pub t_ns: u64,
    pub width: u32,
    pub height: u32,
    /// `width * height * 3` bytes.
    pub rgb: &'a [u8],
}

impl<'a> Frame<'a> {
    /// The frame, or `None` when `rgb` is not `width * height * 3` bytes or
    /// the picture is empty.
    pub fn new(t_ns: u64, width: u32, height: u32, rgb: &'a [u8]) -> Option<Self> {
        let len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(3)?;
        (len > 0 && rgb.len() == len).then_some(Self {
            t_ns,
            width,
            height,
            rgb,
        })
    }

    pub(crate) fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (y as usize * self.width as usize + x as usize) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

/// A part of the picture, in pixels: `left..right` by `top..bottom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl Region {
    /// The part of this region inside a `width` by `height` picture.
    pub(crate) fn within(self, width: u32, height: u32) -> Self {
        let right = self.right.min(width);
        let bottom = self.bottom.min(height);
        Self {
            left: self.left.min(right),
            top: self.top.min(bottom),
            right,
            bottom,
        }
    }

    pub(crate) fn width(self) -> u32 {
        self.right - self.left
    }

    pub(crate) fn height(self) -> u32 {
        self.bottom - self.top
    }
}
