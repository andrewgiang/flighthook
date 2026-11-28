//! The putt tracker: frames in, [`Event`]s out.
//!
//! A ball is the largest round thing that stands out from the mat. Lying
//! still for [`REST_NS`] arms the tracker, which then learns that ball's
//! color. The putt is that ball leaving its spot: while it is in view (up to
//! [`WINDOW_NS`]) each frame gives a sample, and the putt is measured from
//! them.
//!
//! - **Speed** is how far the ball's leading edge moves between the first
//!   and the last sample. The leading edge is where the ball is when a
//!   frame's exposure ends, however long the exposure smeared it and even in
//!   the frame the putter struck it in.
//! - **Direction** is the line from the rest spot to the last sample's
//!   center, against the aim line.
//! - **Scale** is the resting ball's radius against a golf ball's
//!   ([`crate::BALL_RADIUS_MM`]), measured with the learned color (whose
//!   edge is halfway from mat to ball, so focus and light do not move it),
//!   unless the settings give the scale.
//!
//! A ball that rolls through the picture never lay still, so it is never a
//! putt.

use std::f64::consts::PI;

use crate::blob::{Blob, Finder};
use crate::model::{BallModel, Mat};
use crate::{BALL_RADIUS_MM, Frame, Region};

/// How long a ball lies still before the tracker is armed.
const REST_NS: u64 = 400_000_000;
/// How long an armed ball may be out of sight (a hand, a shadow) before the
/// tracker is disarmed.
const LOST_NS: u64 = 500_000_000;
/// How long a putt is followed once it has three samples.
const WINDOW_NS: u64 = 150_000_000;
/// The most samples of one putt.
const MAX_SAMPLES: usize = 32;
/// The smallest ball, in pixels of radius.
const MIN_RADIUS: f64 = 4.0;
/// The share of the rest spot that must stay ball-colored for the ball to
/// still be there.
const COVER: f64 = 0.6;
/// The least area of a moving ball's blob, as a share of the resting ball's
/// (motion blur thins it).
const MOVED_AREA: f64 = 0.25;
/// The slowest putt, m/s (0.5 mph).
const MIN_SPEED: f64 = 0.223_52;
/// The fastest putt, m/s (25 mph).
const MAX_SPEED: f64 = 11.176;
/// The widest putt, degrees off the aim line.
const MAX_DIRECTION: f64 = 40.0;

/// The direction of the target in the picture (x to the right, y down), as
/// seen by a camera that looks down at the mat. It belongs to the room, not
/// to the golfer's hand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aim {
    pub dx: f64,
    pub dy: f64,
}

impl Aim {
    pub const RIGHT: Self = Self { dx: 1.0, dy: 0.0 };
    pub const LEFT: Self = Self { dx: -1.0, dy: 0.0 };
    pub const UP: Self = Self { dx: 0.0, dy: -1.0 };
    pub const DOWN: Self = Self { dx: 0.0, dy: 1.0 };

    /// The aim line through two points of the picture, toward `to`.
    pub fn through(from: (f64, f64), to: (f64, f64)) -> Self {
        Self {
            dx: to.0 - from.0,
            dy: to.1 - from.1,
        }
    }

    /// The unit direction; [`Aim::RIGHT`]'s for a line with no length.
    fn unit(self) -> (f64, f64) {
        let len = self.dx.hypot(self.dy);
        if len > 0.0 && len.is_finite() {
            (self.dx / len, self.dy / len)
        } else {
            (1.0, 0.0)
        }
    }
}

impl Default for Aim {
    fn default() -> Self {
        Self::RIGHT
    }
}

/// What the tracker is told. The defaults need no setup: the target to the
/// right of the picture, the scale from the ball's size, the whole picture.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Settings {
    /// Where the target is in the picture.
    pub aim: Aim,
    /// The camera's picture is mirrored (left and right swapped).
    pub mirrored: bool,
    /// Millimeters per pixel at the mat, when it was measured by hand;
    /// `None` takes it from the ball's size.
    pub mm_per_px: Option<f64>,
    /// The part of the picture to look at; `None` is all of it. The mat must
    /// fill most of it.
    pub region: Option<Region>,
}

/// A ball in the picture, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ball {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
}

/// A measured putt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Putt {
    /// Ball speed, m/s.
    pub speed_mps: f64,
    /// Launch direction off the aim line, degrees; positive is right of the
    /// target as the golfer sees it.
    pub direction_deg: f64,
    /// When the ball left its spot (estimated), on the frames' clock.
    pub t_ns: u64,
    /// How many frames the putt was measured over.
    pub frames: usize,
    /// The scale the speed was measured with.
    pub mm_per_px: f64,
    /// How much longer than a ball the moving ball looked, in ball
    /// diameters: 0 while the exposure smears it by less than its own size.
    /// Above 0 the shutter is slow (low light), and faster putts fade out.
    pub blur: f64,
    /// How far the ball stood out from the mat (1 is barely seen).
    pub contrast: f64,
}

/// Why an armed ball that left its spot was not a putt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Misread {
    /// The ball was seen moving in fewer than two frames: it left the
    /// picture too fast, or was hidden.
    TooFewFrames,
    /// Slower than 0.5 mph (m/s): a nudge.
    TooSlow(f64),
    /// Faster than 25 mph (m/s): not a putt.
    TooFast(f64),
    /// More than 40 degrees off the aim line (degrees).
    OffLine(f64),
}

/// What a frame brought.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// A ball lay still: the tracker is armed.
    Armed {
        ball: Ball,
        /// How far the ball stands out from the mat (1 is barely seen).
        contrast: f64,
    },
    /// The armed ball went without a putt (picked up, hidden for long).
    Disarmed,
    /// The armed ball was putted. The tracker is no longer armed.
    Putt(Putt),
    /// The armed ball left its spot, but not as a putt. The tracker is no
    /// longer armed.
    Misread(Misread),
}

/// A ball lying still: the means over its frames.
#[derive(Debug, Clone, Copy)]
struct Rest {
    since_ns: u64,
    frames: f64,
    x: f64,
    y: f64,
    radius: f64,
}

impl Rest {
    fn start(t_ns: u64) -> Self {
        Self {
            since_ns: t_ns,
            frames: 0.0,
            x: 0.0,
            y: 0.0,
            radius: 0.0,
        }
    }

    fn add(&mut self, blob: &Blob) {
        self.frames += 1.0;
        self.x += (blob.x - self.x) / self.frames;
        self.y += (blob.y - self.y) / self.frames;
        self.radius += (blob.radius() - self.radius) / self.frames;
    }

    fn distance(&self, blob: &Blob) -> f64 {
        (blob.x - self.x).hypot(blob.y - self.y)
    }

    /// Whether `blob` is this ball, still where it was.
    fn holds(&self, blob: &Blob) -> bool {
        self.distance(blob) <= (0.12 * self.radius).max(1.0)
    }

    /// How far its center must move for the ball to have left.
    fn launch(&self) -> f64 {
        (0.5 * self.radius).max(2.0)
    }

    fn area(&self) -> f64 {
        PI * self.radius * self.radius
    }

    fn ball(&self) -> Ball {
        Ball {
            x: self.x,
            y: self.y,
            radius: self.radius,
        }
    }
}

/// One frame of a moving ball, measured from its rest spot.
#[derive(Debug, Clone, Copy)]
struct Sample {
    t_ns: u64,
    x: f64,
    y: f64,
    /// The center's distance from the rest spot.
    along: f64,
    /// The leading edge's distance from the rest spot.
    lead: f64,
    /// The blob's length along its path.
    length: f64,
}

#[derive(Debug)]
struct Track {
    rest: Rest,
    model: BallModel,
    samples: Vec<Sample>,
}

#[derive(Debug)]
enum State {
    Searching(Option<Rest>),
    Armed {
        rest: Rest,
        model: BallModel,
        /// When the ball was last seen on its spot.
        seen_ns: u64,
        /// The ball's radius by its learned color: sum and count.
        radius: (f64, f64),
    },
    Tracking(Track),
}

/// Follows one ball through a camera's frames. See the module's text.
#[derive(Debug)]
pub struct Tracker {
    settings: Settings,
    finder: Finder,
    state: State,
    last_ns: Option<u64>,
    ball: Option<Ball>,
}

impl Tracker {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            finder: Finder::default(),
            state: State::Searching(None),
            last_ns: None,
            ball: None,
        }
    }

    /// New settings, from the next frame on. A putt under way is measured
    /// with them.
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// Whether a ball lies still, ready to be putted.
    pub fn armed(&self) -> bool {
        matches!(self.state, State::Armed { .. })
    }

    /// The ball in the newest frame, if one was seen.
    pub fn ball(&self) -> Option<Ball> {
        self.ball
    }

    /// Forget the ball: the next one must come to rest again. The host calls
    /// it when it stops looking (the game left putting mode).
    pub fn reset(&mut self) {
        self.state = State::Searching(None);
        self.ball = None;
    }

    /// Take the next frame. A frame not later than the one before is
    /// skipped.
    pub fn step(&mut self, frame: &Frame<'_>) -> Option<Event> {
        if self.last_ns.is_some_and(|last| frame.t_ns <= last) {
            return None;
        }
        self.last_ns = Some(frame.t_ns);
        let full = Region {
            left: 0,
            top: 0,
            right: frame.width,
            bottom: frame.height,
        };
        let region = self
            .settings
            .region
            .unwrap_or(full)
            .within(frame.width, frame.height);
        let mat = Mat::measure(frame, region);
        let model = match &self.state {
            State::Searching(_) => None,
            State::Armed { model, .. } | State::Tracking(Track { model, .. }) => Some(*model),
        };
        let min_area = PI * MIN_RADIUS * MIN_RADIUS * MOVED_AREA;
        self.finder.find(frame, region, min_area, |p| {
            mat.is_some_and(|mat| mat.is_ball(p, model.as_ref()))
        });
        let state = std::mem::replace(&mut self.state, State::Searching(None));
        let (state, event) = match state {
            State::Searching(rest) => self.search(frame, region, mat.as_ref(), rest),
            State::Armed {
                rest,
                model,
                seen_ns,
                radius,
            } => self.hold(frame, region, rest, model, seen_ns, radius),
            State::Tracking(track) => self.follow(frame, region, track),
        };
        self.state = state;
        event
    }

    /// No ball at rest yet: follow the largest round blob until it has lain
    /// still for long enough, then learn its color.
    fn search(
        &mut self,
        frame: &Frame<'_>,
        region: Region,
        mat: Option<&Mat>,
        rest: Option<Rest>,
    ) -> (State, Option<Event>) {
        let largest = f64::from(region.width().min(region.height())) / 4.0;
        let found = self
            .finder
            .blobs()
            .iter()
            .filter(|b| b.is_round() && !b.touches(region))
            .filter(|b| (MIN_RADIUS..=largest).contains(&b.radius()))
            .max_by(|a, b| a.area.total_cmp(&b.area));
        self.ball = found.map(|b| Ball {
            x: b.x,
            y: b.y,
            radius: b.radius(),
        });
        let (Some(blob), Some(mat)) = (found, mat) else {
            return (State::Searching(None), None);
        };
        let mut rest = rest
            .filter(|r| r.holds(blob))
            .unwrap_or(Rest::start(frame.t_ns));
        rest.add(blob);
        if frame.t_ns - rest.since_ns < REST_NS {
            return (State::Searching(Some(rest)), None);
        }
        let pixels = self
            .finder
            .spans(blob)
            .iter()
            .flat_map(|s| (s.left..=s.right).map(move |x| frame.pixel(x, s.y)));
        let Some(model) = mat.learn(pixels) else {
            return (State::Searching(Some(rest)), None);
        };
        let event = Event::Armed {
            ball: rest.ball(),
            contrast: f64::from(model.contrast),
        };
        (
            State::Armed {
                rest,
                model,
                seen_ns: frame.t_ns,
                radius: (0.0, 0.0),
            },
            Some(event),
        )
    }

    /// Armed: the ball is on its spot until the spot is no longer its color.
    /// What is near it (the putter at address) does not matter.
    fn hold(
        &mut self,
        frame: &Frame<'_>,
        region: Region,
        mut rest: Rest,
        model: BallModel,
        seen_ns: u64,
        mut radius: (f64, f64),
    ) -> (State, Option<Event>) {
        if self.finder.coverage(rest.x, rest.y, 0.8 * rest.radius) >= COVER {
            let alone = self
                .finder
                .blobs()
                .iter()
                .find(|b| b.contains(rest.x, rest.y) && b.is_round() && rest.holds(b));
            if let Some(blob) = alone {
                radius = (radius.0 + blob.radius(), radius.1 + 1.0);
            }
            self.ball = Some(rest.ball());
            return (
                State::Armed {
                    rest,
                    model,
                    seen_ns: frame.t_ns,
                    radius,
                },
                None,
            );
        }
        if radius.1 > 0.0 {
            rest.radius = radius.0 / radius.1;
        }
        let track = Track {
            rest,
            model,
            samples: Vec::new(),
        };
        if Self::pick(&self.finder, &track).is_some() {
            return self.follow(frame, region, track);
        }
        self.ball = None;
        if frame.t_ns - seen_ns > LOST_NS {
            return (State::Searching(None), Some(Event::Disarmed));
        }
        (
            State::Armed {
                rest,
                model,
                seen_ns,
                radius,
            },
            None,
        )
    }

    /// The moving ball among the frame's blobs: the largest one off the
    /// spot at first, then the one on the line the ball took.
    fn pick<'a>(finder: &'a Finder, track: &Track) -> Option<&'a Blob> {
        let rest = &track.rest;
        let moved = finder
            .blobs()
            .iter()
            .filter(|b| b.area >= MOVED_AREA * rest.area() && rest.distance(b) >= rest.launch());
        let Some(last) = track.samples.last() else {
            return moved.max_by(|a, b| a.area.total_cmp(&b.area));
        };
        let (ux, uy) = (
            (last.x - rest.x) / last.along,
            (last.y - rest.y) / last.along,
        );
        let place = |b: &Blob| {
            let (dx, dy) = (b.x - rest.x, b.y - rest.y);
            (dx * ux + dy * uy, (dx * uy - dy * ux).abs())
        };
        moved
            .filter(|b| {
                let (along, off) = place(b);
                along >= last.along - 1.0 && off <= 2.0 * rest.radius + 0.2 * along
            })
            .min_by(|a, b| place(a).1.total_cmp(&place(b).1))
    }

    /// A putt under way: take this frame's sample, or measure the putt when
    /// the ball is gone, at the edge, or followed for long enough.
    fn follow(
        &mut self,
        frame: &Frame<'_>,
        region: Region,
        mut track: Track,
    ) -> (State, Option<Event>) {
        let Some(blob) = Self::pick(&self.finder, &track) else {
            self.ball = None;
            return self.finish(&track);
        };
        self.ball = Some(Ball {
            x: blob.x,
            y: blob.y,
            radius: blob.radius(),
        });
        if blob.touches(region) {
            return self.finish(&track);
        }
        let rest = &track.rest;
        let along = rest.distance(blob);
        let dir = ((blob.x - rest.x) / along, (blob.y - rest.y) / along);
        let (trail, lead) = self.finder.extent(blob, (rest.x, rest.y), dir);
        track.samples.push(Sample {
            t_ns: frame.t_ns,
            x: blob.x,
            y: blob.y,
            along,
            lead,
            length: lead - trail,
        });
        let followed = frame.t_ns - track.samples[0].t_ns;
        if (track.samples.len() >= 3 && followed >= WINDOW_NS) || track.samples.len() >= MAX_SAMPLES
        {
            return self.finish(&track);
        }
        (State::Tracking(track), None)
    }

    fn finish(&self, track: &Track) -> (State, Option<Event>) {
        let event = match self.measure(track) {
            Ok(putt) => Event::Putt(putt),
            Err(misread) => Event::Misread(misread),
        };
        (State::Searching(None), Some(event))
    }

    fn measure(&self, track: &Track) -> Result<Putt, Misread> {
        let rest = &track.rest;
        let [first, .., last] = track.samples.as_slice() else {
            return Err(Misread::TooFewFrames);
        };
        let seconds = (last.t_ns - first.t_ns) as f64 / 1e9;
        let px_per_s = (last.lead - first.lead) / seconds;
        let mm_per_px = self
            .settings
            .mm_per_px
            .filter(|scale| scale.is_finite() && *scale > 0.0)
            .unwrap_or(BALL_RADIUS_MM / rest.radius);
        let speed_mps = px_per_s * mm_per_px / 1000.0;
        if speed_mps < MIN_SPEED {
            return Err(Misread::TooSlow(speed_mps.max(0.0)));
        }
        if speed_mps > MAX_SPEED {
            return Err(Misread::TooFast(speed_mps));
        }
        let (ax, ay) = self.settings.aim.unit();
        let (vx, vy) = (last.x - rest.x, last.y - rest.y);
        // Seen from above with y down, a turn from the aim line toward +y is
        // a turn to the golfer's right.
        let turn = (ax * vy - ay * vx).atan2(ax * vx + ay * vy).to_degrees();
        let direction_deg = if self.settings.mirrored { -turn } else { turn };
        if direction_deg.abs() > MAX_DIRECTION {
            return Err(Misread::OffLine(direction_deg));
        }
        // At rest the leading edge is one radius from the center.
        let since_launch = ((first.lead - rest.radius).max(0.0) / px_per_s * 1e9) as u64;
        // The last sample: the first may be the frame of the strike, whose
        // streak starts at the rest spot.
        let blur = (last.length / (2.0 * rest.radius) - 1.0).max(0.0);
        Ok(Putt {
            speed_mps,
            direction_deg,
            t_ns: first.t_ns.saturating_sub(since_launch),
            frames: track.samples.len(),
            mm_per_px,
            blur,
            contrast: f64::from(track.model.contrast),
        })
    }
}

#[cfg(test)]
mod tests;
