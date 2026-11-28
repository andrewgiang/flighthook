//! [`WebcamPutt`]: the tracker on a camera as a
//! [`flightrelay`](https://crates.io/crates/flightrelay) launch monitor
//! driver (feature `driver`).
//!
//! The driver opens the camera the settings name (or the only one there is)
//! through stance, in a mode at least 640 pixels wide at the camera's
//! fastest rate, and gives its frames to a [`Tracker`]. Each putt is
//! `shot.trigger` (dated at the strike) → `shot.launch` (ball speed and
//! launch direction; no vertical launch and no spin, which a camera above
//! the mat does not see) → `shot.finished`. Its shots are putts whatever the
//! club (the driver's fixed mode).
//!
//! **It looks only in putting mode.** While the turn's mode is not putting,
//! frames are dropped undecoded, the tracker is reset and the actor is
//! blocked by `not_armed`, so nothing that rolls past the camera during full
//! swings is a shot. In putting mode the actor is ready while a ball lies
//! still in view.
//!
//! Telemetry: `camera` (its name), `mode` (the video mode), `fps` (frames
//! per second achieved), `ball` (`waiting for putting mode`, `none`, `seen`
//! or `ready`), `scale` (mm per pixel), `contrast` (how far the ball stands
//! out from the mat; 1 is barely) and `last_misread` (why the last stroke
//! was not sent, `none` after a putt). A camera slower than 60 fps, a ball
//! that barely stands out and a putt smeared by a slow shutter are each
//! said once, with what to do.
//!
//! A camera that cannot be opened is an alert with what to do, and a retry
//! with a growing delay; on a platform without cameras the driver gives up.
//! When the camera stops delivering, the session ends and the host
//! reconnects.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use flightrelay::config::{ConfigError, DriverConfig};
use flightrelay::driver::{
    Activity, Backoff, ConnectCtx, DeviceIdentity, DriverInfo, Events, FrpDriver, FrpSession,
    Level, Live, NoAction, SessionEnd, ShotIds, Stopped, TurnHints,
};
use flightrelay::{Launch, Mode, Severity, Source, Velocity};

use crate::config::{Config, VideoMode};
use crate::{BALL_RADIUS_MM, Event, Frame, Misread, Putt, Tracker};

/// The driver kind, for logs and config tables.
pub const KIND: &str = "webcam_putt";
/// The model the device reports.
pub const MODEL: &str = "Webcam putting";
/// The manufacturer the device reports.
pub const MANUFACTURER: &str = "flighthook";

const MPH: f64 = 0.447_04;
/// Below this frame rate fast putts are in view for too few frames.
const GOOD_FPS: f64 = 55.0;
/// Above this blur the shutter is slow enough to say so (a sharp ball
/// measures a little above 0).
const BLURRED: f64 = 0.2;
/// Below this contrast the ball is hard to tell from the mat.
const GOOD_CONTRAST: f64 = 1.5;

/// Why the camera gives no pictures.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("stopped")]
    Stopped,
    #[error("cameras are not supported on this platform")]
    Unsupported,
    #[error("no camera found")]
    NoCamera,
    #[error("found {0} cameras; pick one on the card")]
    Ambiguous(usize),
    #[error("the camera the card names is not connected")]
    NotFound,
    #[error("the camera has no MJPEG mode {0}")]
    NoMode(String),
    #[error("cannot open the camera (is another program or card using it?): {0}")]
    Open(String),
    #[error("the camera stopped: {0}")]
    Lost(String),
}

impl From<Stopped> for Error {
    fn from(_: Stopped) -> Self {
        Self::Stopped
    }
}

/// One decoded picture from the camera.
#[derive(Debug, Clone)]
pub struct Picture {
    /// When it was captured, on the feed's clock ([`Feed::now_ns`]).
    pub t_ns: u64,
    pub width: u32,
    pub height: u32,
    /// Packed RGB, `width * height * 3` bytes.
    pub rgb: Vec<u8>,
}

/// Where a session's pictures come from: the camera, or a test.
pub trait Feed: Send {
    /// The pictures that arrived since the last call, oldest first. With
    /// `wanted` false they are dropped undecoded and none is returned.
    ///
    /// # Errors
    /// [`Error::Lost`] when the camera stopped delivering.
    fn poll(&mut self, wanted: bool) -> Result<Vec<Picture>, Error>;
    /// The time now on the clock the pictures are dated on.
    fn now_ns(&self) -> u64;
    /// The camera's stable id.
    fn id(&self) -> String;
    /// The camera's name, for display.
    fn name(&self) -> String;
    /// The video mode, e.g. `640x480@60`.
    fn mode(&self) -> String;
}

/// The camera, read on stance's capture thread.
struct CameraFeed {
    capture: stance::Capture,
    cursor: Option<u64>,
}

impl Feed for CameraFeed {
    fn poll(&mut self, wanted: bool) -> Result<Vec<Picture>, Error> {
        let frames = self.capture.frames_after(self.cursor);
        let Some(last) = frames.last() else {
            if let stance::CaptureStatus::Failed(error) = self.capture.status() {
                return Err(Error::Lost(error.to_string()));
            }
            return Ok(Vec::new());
        };
        self.cursor = Some(last.seq);
        if !wanted {
            return Ok(Vec::new());
        }
        Ok(frames.iter().filter_map(decode).collect())
    }

    fn now_ns(&self) -> u64 {
        stance::clock::now_ns()
    }

    fn id(&self) -> String {
        self.capture.info().id.clone()
    }

    fn name(&self) -> String {
        self.capture.info().name.clone()
    }

    fn mode(&self) -> String {
        let format = self.capture.format();
        format!("{}x{}@{:.0}", format.width, format.height, format.fps())
    }
}

/// A camera frame as RGB; `None` for a frame that does not decode (a
/// camera's occasional broken frame).
fn decode(frame: &stance::Frame) -> Option<Picture> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    let jpeg = stance::jpeg::ensure_huffman(&frame.jpeg);
    let mut decoder = zune_jpeg::JpegDecoder::new(ZCursor::new(&*jpeg));
    let rgb = decoder.decode().ok()?;
    let info = decoder.info()?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    (rgb.len() == width as usize * height as usize * 3).then_some(Picture {
        t_ns: frame.device_ns.unwrap_or(frame.host_ns),
        width,
        height,
        rgb,
    })
}

/// The mode to ask a camera for. `auto` is the fastest MJPEG mode (up to
/// 120 fps) at least 640 pixels wide, at its smallest size: speed first,
/// because a putt is in view for a few frames, and no more pixels than the
/// ball needs, because every frame is decoded.
fn request(info: &stance::CameraInfo, mode: VideoMode) -> Result<stance::FormatRequest, Error> {
    match mode {
        VideoMode::Exact { width, height, fps } => {
            Ok(stance::FormatRequest::Mode { width, height, fps })
        }
        VideoMode::Auto => {
            let usable = |f: &&stance::Format| f.fps() <= stance::camera::AUTO_MAX_FPS + 0.5;
            let wide = |f: &&stance::Format| f.width >= 640;
            let mut formats: Vec<_> = info.mjpeg_formats().filter(usable).filter(wide).collect();
            if formats.is_empty() {
                formats = info.mjpeg_formats().filter(usable).collect();
            }
            formats
                .into_iter()
                .max_by(|a, b| {
                    let rate = |f: &stance::Format| (f.fps() * 2.0).round();
                    rate(a).total_cmp(&rate(b)).then(b.area().cmp(&a.area()))
                })
                .map(|f| stance::FormatRequest::Mode {
                    width: f.width,
                    height: f.height,
                    fps: f.fps(),
                })
                .ok_or_else(|| Error::NoMode("this card can use".to_owned()))
        }
    }
}

/// Open the camera `config` names, or the only one.
fn open(config: &Config) -> Result<Box<dyn Feed>, Error> {
    let cameras = stance::list().map_err(|error| match error {
        stance::Error::Unsupported => Error::Unsupported,
        other => Error::Open(other.to_string()),
    })?;
    let info = match config.camera() {
        Some(id) => cameras.iter().find(|c| c.id == id).ok_or(Error::NotFound)?,
        None => match cameras.as_slice() {
            [] => return Err(Error::NoCamera),
            [only] => only,
            many => return Err(Error::Ambiguous(many.len())),
        },
    };
    let mode = VideoMode::parse(&config.mode).unwrap_or(VideoMode::Auto);
    let request = request(info, mode)?;
    let id = info.id.clone();
    let mut capture = stance::CaptureConfig::default();
    capture.thread_name = "putting-camera".to_owned();
    let capture =
        stance::Capture::start(capture, move || stance::open(&id, &request)).map_err(|error| {
            match error {
                stance::Error::Unsupported => Error::Unsupported,
                stance::Error::NotFound(_) => Error::NotFound,
                stance::Error::NoMjpeg { .. } => Error::NoMode("at all".to_owned()),
                stance::Error::NoMatchingFormat { request, .. } => Error::NoMode(request),
                other => Error::Open(other.to_string()),
            }
        })?;
    Ok(Box::new(CameraFeed {
        capture,
        cursor: None,
    }))
}

/// The webcam putting launch monitor. See the [module docs](self).
#[derive(Debug)]
pub struct WebcamPutt {
    settings: Config,
    /// The settings a running session follows.
    live: Live<Config>,
    ids: ShotIds,
}

impl WebcamPutt {
    /// A session over `feed`, opening nothing: what
    /// [`connect`](FrpDriver::connect) does once the camera is open.
    pub fn session(&self, feed: Box<dyn Feed>, hints: TurnHints) -> PuttSession {
        let identity = DeviceIdentity::new(feed.id())
            .with_manufacturer(MANUFACTURER)
            .with_model(MODEL)
            .with_firmware(env!("CARGO_PKG_VERSION"))
            .with_label(format!("{} {}", feed.name(), feed.mode()));
        PuttSession {
            tracker: Tracker::new(self.settings.settings()),
            feed,
            identity,
            ids: self.ids.clone(),
            live: self.live.clone(),
            applied: self.settings.clone(),
            putting: hints.mode == Some(Mode::Putting),
            started: false,
            ready: false,
            ball: "",
            rate: Rate::default(),
            said: Said::default(),
        }
    }
}

impl FrpDriver for WebcamPutt {
    type Config = Config;
    type Error = Error;
    type Action = NoAction;
    type Session = PuttSession;

    /// Opening a camera can take seconds; closing joins its capture thread.
    const STOP_WAIT: Duration = Duration::from_secs(4);

    fn info(_: &Config) -> DriverInfo {
        DriverInfo::new(KIND, MODEL, Source::Measured)
            .with_manufacturer(MANUFACTURER)
            .with_fixed_mode(Mode::Putting)
            .exclusive()
            .with_telemetry(&[
                ("camera", "none"),
                ("mode", "unknown"),
                ("fps", "unknown"),
                ("ball", "none"),
                ("scale", "unknown"),
                ("contrast", "unknown"),
                ("last_misread", "none"),
            ])
    }

    fn new(config: Config) -> Result<Self, ConfigError> {
        DriverConfig::validate(&config)?;
        Ok(Self {
            live: Live::new(config.clone()),
            settings: config,
            ids: ShotIds::new(),
        })
    }

    fn config(&self) -> &Config {
        &self.settings
    }

    fn connect(&mut self, ctx: &mut ConnectCtx<'_>) -> Result<PuttSession, Error> {
        ctx.tick()?;
        ctx.out.phase("connecting");
        let config = self.settings.clone();
        // A camera opened after a stop is dropped, which closes it.
        let opened = ctx.run_blocking(Self::STOP_WAIT, move |_, _| open(&config), drop)?;
        let feed = opened.map_err(|error| Error::Open(error.to_string()))??;
        ctx.tick()?;
        ctx.out.log(
            Level::Info,
            format!("opened {} at {}", feed.name(), feed.mode()),
        );
        ctx.out.phase("measuring");
        Ok(self.session(feed, *ctx.hints()))
    }

    fn retry_delay(
        &mut self,
        ended: &SessionEnd<'_, Error>,
        backoff: &mut Backoff,
        out: &mut Events<'_>,
    ) -> Option<Duration> {
        let give_up = matches!(ended.error, Error::Unsupported);
        let severity = if give_up {
            Severity::Error
        } else {
            Severity::Warn
        };
        out.alert(severity, ended.error.to_string());
        (!give_up).then(|| backoff.delay(ended.connected_for))
    }

    fn apply_config(&mut self, new: &Config) {
        self.settings = new.clone();
        self.live.set(new.clone());
    }
}

/// The frame rate achieved, measured over each second of frames.
#[derive(Debug, Default)]
struct Rate {
    since_ns: Option<u64>,
    frames: u32,
    shown: Option<u32>,
}

impl Rate {
    /// Count a frame; the rate when a second is full and it changed.
    fn count(&mut self, t_ns: u64) -> Option<f64> {
        let since = *self.since_ns.get_or_insert(t_ns);
        self.frames += 1;
        let span = t_ns.saturating_sub(since);
        if span < 1_000_000_000 {
            return None;
        }
        let fps = f64::from(self.frames - 1) / (span as f64 / 1e9);
        self.since_ns = Some(t_ns);
        self.frames = 1;
        let rounded = fps.round() as u32;
        (self.shown.replace(rounded) != Some(rounded)).then_some(fps)
    }
}

/// What a session has already said once.
#[derive(Debug, Default)]
struct Said {
    slow: bool,
    faint: bool,
    blurred: bool,
}

/// A camera being watched for putts.
pub struct PuttSession {
    feed: Box<dyn Feed>,
    identity: DeviceIdentity,
    tracker: Tracker,
    ids: ShotIds,
    live: Live<Config>,
    /// The settings in effect.
    applied: Config,
    /// Whether the turn's mode is putting.
    putting: bool,
    /// Whether the session's telemetry has been sent.
    started: bool,
    /// The readiness last sent.
    ready: bool,
    /// The `ball` telemetry last sent.
    ball: &'static str,
    rate: Rate,
    said: Said,
}

impl std::fmt::Debug for PuttSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PuttSession")
            .field("identity", &self.identity)
            .field("putting", &self.putting)
            .finish_non_exhaustive()
    }
}

impl PuttSession {
    /// The scale in use for a ball of `radius` pixels.
    fn scale(&self, radius: f64) -> f64 {
        self.applied.mm_per_px.unwrap_or(BALL_RADIUS_MM / radius)
    }

    /// The UTC time, in ms, of the moment `t_ns` on the feed's clock.
    fn utc_ms(&self, t_ns: u64) -> Option<u64> {
        let ago = Duration::from_nanos(self.feed.now_ns().saturating_sub(t_ns));
        let then = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .checked_sub(ago)?;
        u64::try_from(then.as_millis()).ok()
    }

    fn handle(&mut self, event: Event, out: &mut Events<'_>) {
        match event {
            Event::Armed { ball, contrast } => {
                out.telemetry([
                    ("scale", format!("{:.2} mm/px", self.scale(ball.radius))),
                    ("contrast", format!("{contrast:.1}")),
                ]);
                if contrast < GOOD_CONTRAST && !std::mem::replace(&mut self.said.faint, true) {
                    out.alert(
                        Severity::Warn,
                        "the ball barely stands out from the mat; add light, or use a ball of \
                         another color",
                    );
                }
            }
            Event::Disarmed => {}
            Event::Putt(putt) => self.send(&putt, out),
            Event::Misread(misread) => {
                let why = match misread {
                    Misread::TooFewFrames => "the ball left the picture too fast".to_owned(),
                    Misread::TooSlow(mps) => format!("too slow ({:.1} mph)", mps / MPH),
                    Misread::TooFast(mps) => format!("too fast ({:.0} mph)", mps / MPH),
                    Misread::OffLine(deg) => format!("{:.0} deg off the aim line", deg.abs()),
                };
                out.log(Level::Info, format!("not a putt: {why}"));
                out.telemetry([("last_misread", why)]);
            }
        }
    }

    fn send(&mut self, putt: &Putt, out: &mut Events<'_>) {
        if putt.blur > BLURRED && !std::mem::replace(&mut self.said.blurred, true) {
            out.alert(
                Severity::Warn,
                "the moving ball is smeared (slow shutter): add light over the mat, or fast \
                 putts will misread",
            );
        }
        if !out.shots_allowed() {
            out.log(
                Level::Info,
                format!(
                    "putt not sent: the host is holding shots ({:.1} mph)",
                    putt.speed_mps / MPH
                ),
            );
            return;
        }
        out.telemetry([("last_misread", "none")]);
        let key = self.ids.next_key();
        out.shot_trigger(key.clone(), self.utc_ms(putt.t_ns));
        out.launch(
            key.clone(),
            Launch {
                launch_speed: Some(Velocity::MetersPerSecond(putt.speed_mps)),
                // Positive to the right of the target line, as the tracker's.
                launch_azimuth: Some(putt.direction_deg),
                ..Launch::default()
            },
        );
        out.shot_finished(key);
    }

    /// Send the readiness and the `ball` row when they changed.
    fn report(&mut self, out: &mut Events<'_>) {
        let ready = self.putting && self.tracker.armed();
        if ready != self.ready {
            self.ready = ready;
            out.ready(ready);
        }
        let ball = if !self.putting {
            "waiting for putting mode"
        } else if ready {
            "ready"
        } else if self.tracker.ball().is_some() {
            "seen"
        } else {
            "none"
        };
        if ball != self.ball {
            self.ball = ball;
            out.telemetry([("ball", ball)]);
        }
    }
}

impl FrpSession for PuttSession {
    type Error = Error;
    type Action = NoAction;

    fn step(&mut self, _now: Instant, out: &mut Events<'_>) -> Result<Activity, Error> {
        // The camera's clock is the session's clock: a putt is timed by its
        // frames, so `now` is not read.
        let live = self.live.get();
        if live != self.applied {
            self.tracker.set_settings(live.settings());
            self.applied = live;
        }
        if !self.started {
            self.started = true;
            out.telemetry([("camera", self.feed.name()), ("mode", self.feed.mode())]);
        }
        let pictures = self.feed.poll(self.putting)?;
        let active = !pictures.is_empty();
        for picture in &pictures {
            if let Some(fps) = self.rate.count(picture.t_ns) {
                out.telemetry([("fps", format!("{fps:.0}"))]);
                if fps < GOOD_FPS && !std::mem::replace(&mut self.said.slow, true) {
                    out.alert(
                        Severity::Warn,
                        format!(
                            "the camera delivers {fps:.0} frames per second; below 60, fast \
                             putts may misread (try a smaller video mode, or more light)"
                        ),
                    );
                }
            }
            let frame = Frame::new(picture.t_ns, picture.width, picture.height, &picture.rgb);
            if let Some(event) = frame.and_then(|frame| self.tracker.step(&frame)) {
                self.handle(event, out);
            }
        }
        self.report(out);
        Ok(if active {
            Activity::Active
        } else {
            Activity::Idle
        })
    }

    fn hints(&mut self, hints: &TurnHints, out: &mut Events<'_>) -> Result<(), Error> {
        let putting = hints.mode == Some(Mode::Putting);
        if putting != self.putting {
            self.putting = putting;
            self.tracker.reset();
            self.rate = Rate::default();
            self.report(out);
        }
        Ok(())
    }

    fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    fn close(self, _out: &mut Events<'_>) {
        // Dropping the feed stops the capture, which closes the camera.
        drop(self.feed);
    }
}

#[cfg(test)]
mod tests;
