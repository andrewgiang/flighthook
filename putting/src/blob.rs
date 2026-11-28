//! The ball-colored pixels of a frame as connected blobs.

use std::f64::consts::PI;
use std::ops::Range;

use crate::{Frame, Region};

/// A connected patch of ball-colored pixels. Its area and center count each
/// row from its first to its last pixel, so a highlight's hole in the middle
/// of a ball does not move them.
#[derive(Debug, Clone)]
pub(crate) struct Blob {
    /// The center, in pixels (a pixel's own center is at +0.5).
    pub(crate) x: f64,
    pub(crate) y: f64,
    /// Pixels, holes filled.
    pub(crate) area: f64,
    /// The bounds: `left..right` by `top..bottom`.
    pub(crate) left: u32,
    pub(crate) top: u32,
    pub(crate) right: u32,
    pub(crate) bottom: u32,
    spans: Range<usize>,
}

/// One row of a blob: `y`, and its pixels `left..=right`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Span {
    pub(crate) y: u32,
    pub(crate) left: u32,
    pub(crate) right: u32,
}

impl Blob {
    /// The radius of the disc with this blob's area.
    pub(crate) fn radius(&self) -> f64 {
        (self.area / PI).sqrt()
    }

    /// Whether the blob has a disc's outline: as wide as high, filling its
    /// bounds as a disc does (pi/4).
    pub(crate) fn is_round(&self) -> bool {
        let w = f64::from(self.right - self.left);
        let h = f64::from(self.bottom - self.top);
        let fill = self.area / (w * h);
        w.min(h) / w.max(h) >= 0.75 && (0.6..=0.92).contains(&fill)
    }

    /// Whether the blob reaches the edge of `region`, where part of it may
    /// be cut off.
    pub(crate) fn touches(&self, region: Region) -> bool {
        self.left <= region.left
            || self.top <= region.top
            || self.right >= region.right
            || self.bottom >= region.bottom
    }

    pub(crate) fn contains(&self, x: f64, y: f64) -> bool {
        x >= f64::from(self.left)
            && x < f64::from(self.right)
            && y >= f64::from(self.top)
            && y < f64::from(self.bottom)
    }
}

/// Finds the blobs of a frame; keeps its buffers from frame to frame.
#[derive(Debug, Default)]
pub(crate) struct Finder {
    /// Per pixel: 0 not ball, 1 ball, 2 ball and in a blob.
    mask: Vec<u8>,
    width: usize,
    height: usize,
    stack: Vec<usize>,
    members: Vec<usize>,
    rows: Vec<(usize, usize)>,
    spans: Vec<Span>,
    blobs: Vec<Blob>,
}

impl Finder {
    /// Find the blobs of `frame` inside `region` whose pixels `is_ball`
    /// accepts, of at least `min_area` pixels.
    pub(crate) fn find(
        &mut self,
        frame: &Frame<'_>,
        region: Region,
        min_area: f64,
        mut is_ball: impl FnMut([u8; 3]) -> bool,
    ) {
        let (w, h) = (frame.width as usize, frame.height as usize);
        self.width = w;
        self.height = h;
        self.mask.clear();
        self.mask.resize(w * h, 0);
        self.blobs.clear();
        self.spans.clear();
        for y in region.top..region.bottom {
            for x in region.left..region.right {
                if is_ball(frame.pixel(x, y)) {
                    self.mask[y as usize * w + x as usize] = 1;
                }
            }
        }
        for y in region.top as usize..region.bottom as usize {
            for x in region.left as usize..region.right as usize {
                if self.mask[y * w + x] == 1 {
                    self.fill(y * w + x, min_area);
                }
            }
        }
    }

    /// Collect the blob that `start` (its first pixel in reading order)
    /// belongs to.
    fn fill(&mut self, start: usize, min_area: f64) {
        let (w, h) = (self.width, self.height);
        self.members.clear();
        self.stack.clear();
        self.mask[start] = 2;
        self.stack.push(start);
        let top = start / w;
        let (mut left, mut right, mut bottom) = (w, 0, top);
        while let Some(i) = self.stack.pop() {
            self.members.push(i);
            let (x, y) = (i % w, i / w);
            left = left.min(x);
            right = right.max(x);
            bottom = bottom.max(y);
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let n = ny * w + nx;
                    if self.mask[n] == 1 {
                        self.mask[n] = 2;
                        self.stack.push(n);
                    }
                }
            }
        }
        self.rows.clear();
        self.rows.resize(bottom - top + 1, (usize::MAX, 0));
        for &i in &self.members {
            let row = &mut self.rows[i / w - top];
            row.0 = row.0.min(i % w);
            row.1 = row.1.max(i % w);
        }
        let (mut area, mut sum_x, mut sum_y) = (0.0, 0.0, 0.0);
        for (row, &(l, r)) in self.rows.iter().enumerate() {
            let n = (r - l + 1) as f64;
            area += n;
            sum_x += n * ((l + r) as f64 / 2.0 + 0.5);
            sum_y += n * ((top + row) as f64 + 0.5);
        }
        if area < min_area {
            return;
        }
        let first = self.spans.len();
        self.spans
            .extend(self.rows.iter().enumerate().map(|(row, &(l, r))| Span {
                y: (top + row) as u32,
                left: l as u32,
                right: r as u32,
            }));
        self.blobs.push(Blob {
            x: sum_x / area,
            y: sum_y / area,
            area,
            left: left as u32,
            top: top as u32,
            right: right as u32 + 1,
            bottom: bottom as u32 + 1,
            spans: first..self.spans.len(),
        });
    }

    /// The blobs of the last frame.
    pub(crate) fn blobs(&self) -> &[Blob] {
        &self.blobs
    }

    /// The rows of a blob of the last frame.
    pub(crate) fn spans(&self, blob: &Blob) -> &[Span] {
        &self.spans[blob.spans.clone()]
    }

    /// How far a blob reaches from `origin` against and along the unit
    /// direction `dir`: its trailing and its leading edge.
    pub(crate) fn extent(&self, blob: &Blob, origin: (f64, f64), dir: (f64, f64)) -> (f64, f64) {
        let mut reach = (f64::MAX, f64::MIN);
        for span in self.spans(blob) {
            for x in [f64::from(span.left), f64::from(span.right) + 1.0] {
                for y in [f64::from(span.y), f64::from(span.y) + 1.0] {
                    let along = (x - origin.0) * dir.0 + (y - origin.1) * dir.1;
                    reach = (reach.0.min(along), reach.1.max(along));
                }
            }
        }
        reach
    }

    /// The share of the disc at (`x`, `y`) of `radius` that is ball-colored
    /// in the last frame.
    pub(crate) fn coverage(&self, x: f64, y: f64, radius: f64) -> f64 {
        let (mut inside, mut ball) = (0u32, 0u32);
        let rows = ((y - radius).floor().max(0.0) as usize)
            ..((y + radius).ceil() as usize + 1).min(self.height);
        let cols = ((x - radius).floor().max(0.0) as usize)
            ..((x + radius).ceil() as usize + 1).min(self.width);
        for py in rows {
            for px in cols.clone() {
                let (dx, dy) = (px as f64 + 0.5 - x, py as f64 + 0.5 - y);
                if dx * dx + dy * dy <= radius * radius {
                    inside += 1;
                    ball += u32::from(self.mask[py * self.width + px] != 0);
                }
            }
        }
        if inside == 0 {
            0.0
        } else {
            f64::from(ball) / f64::from(inside)
        }
    }
}
