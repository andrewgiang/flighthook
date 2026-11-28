//! Test support (tests and feature `testing`): renders a ball on a mat as a
//! camera above it would see it, with exposure blur, uneven light, a shadow
//! and sensor noise.

/// A mat, a ball and the light on them.
#[derive(Debug, Clone)]
pub struct Scene {
    pub width: u32,
    pub height: u32,
    pub mat: [u8; 3],
    pub ball: [u8; 3],
    /// The ball's radius, pixels.
    pub radius: f64,
    /// How long a frame is exposed, seconds: the ball is smeared over where
    /// it was in that time.
    pub exposure_s: f64,
    /// The light on the whole scene (1 is as the colors are given).
    pub gain: f64,
    /// How much of the light is lost from the left edge to the right (0 is
    /// even light).
    pub falloff: f64,
    /// A shadow at half light over the columns `from..to`.
    pub shadow: Option<(u32, u32)>,
    /// Sensor noise: each channel moves by up to this much.
    pub noise: u8,
}

impl Default for Scene {
    /// A yellow ball of 10 px radius on a green mat, 320 by 240, in good
    /// even light.
    fn default() -> Self {
        Self {
            width: 320,
            height: 240,
            mat: [34, 112, 58],
            ball: [232, 214, 48],
            radius: 10.0,
            exposure_s: 1.0 / 500.0,
            gain: 1.0,
            falloff: 0.0,
            shadow: None,
            noise: 3,
        }
    }
}

impl Scene {
    /// Millimeters per pixel, by the ball's size.
    pub fn mm_per_px(&self) -> f64 {
        crate::BALL_RADIUS_MM / self.radius
    }

    /// Pixels per second of a ball at `mps` meters per second.
    pub fn px_per_s(&self, mps: f64) -> f64 {
        mps * 1000.0 / self.mm_per_px()
    }

    /// The RGB frame whose exposure ends at `t_s`, with the ball's center
    /// at `path(t)` (`None`: no ball).
    pub fn render(&self, t_s: f64, path: &dyn Fn(f64) -> Option<(f64, f64)>) -> Vec<u8> {
        const STEPS: usize = 24;
        let (w, h) = (self.width as usize, self.height as usize);
        let mut cover = vec![0.0f32; w * h];
        for step in 0..STEPS {
            let t = t_s - self.exposure_s * (step as f64 + 0.5) / STEPS as f64;
            let Some((cx, cy)) = path(t) else { continue };
            let reach = self.radius + 1.0;
            let rows = ((cy - reach).floor().max(0.0) as usize)
                ..(((cy + reach).ceil().max(0.0)) as usize).min(h);
            let cols = ((cx - reach).floor().max(0.0) as usize)
                ..(((cx + reach).ceil().max(0.0)) as usize).min(w);
            for y in rows {
                for x in cols.clone() {
                    let d = (x as f64 + 0.5 - cx).hypot(y as f64 + 0.5 - cy);
                    cover[y * w + x] +=
                        ((self.radius - d + 0.5).clamp(0.0, 1.0) / STEPS as f64) as f32;
                }
            }
        }
        // A fixed sequence per frame time, so a test renders the same
        // pictures every run.
        let mut seed = (t_s * 1e6) as u64 ^ 0x9E37_79B9_7F4A_7C15;
        let mut noise = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let span = f64::from(self.noise) * 2.0 + 1.0;
            ((seed >> 33) as f64 / f64::from(1u32 << 31) * span).floor() - f64::from(self.noise)
        };
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let mut light = self.gain * (1.0 - self.falloff * x as f64 / w as f64);
                if self
                    .shadow
                    .is_some_and(|(from, to)| (from as usize..to as usize).contains(&x))
                {
                    light *= 0.5;
                }
                let c = f64::from(cover[y * w + x]);
                for ch in 0..3 {
                    let (mat, ball) = (f64::from(self.mat[ch]), f64::from(self.ball[ch]));
                    let value = (mat + (ball - mat) * c) * light + noise();
                    rgb.push(value.round().clamp(0.0, 255.0) as u8);
                }
            }
        }
        rgb
    }
}

/// A ball that lies at `from` until `hit_s`, then rolls at `velocity`
/// pixels per second.
pub fn putt(
    from: (f64, f64),
    hit_s: f64,
    velocity: (f64, f64),
) -> impl Fn(f64) -> Option<(f64, f64)> {
    move |t| {
        let rolled = (t - hit_s).max(0.0);
        Some((from.0 + velocity.0 * rolled, from.1 + velocity.1 * rolled))
    }
}
