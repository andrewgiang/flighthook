use std::collections::VecDeque;

use flightrelay::FrpBody;
use flightrelay::driver::{DeviceEvent, HostFlags, StatusChange};

use super::*;
use crate::synth::{Scene, putt};

const FPS: f64 = 60.0;

/// A camera that delivers the frames of a scene, one per poll.
struct Fake {
    pictures: VecDeque<Picture>,
    now_ns: u64,
    polled: Vec<bool>,
}

impl Fake {
    /// `seconds` of a 5 mph putt 2 degrees right, struck at 0.7 s.
    fn putt(seconds: f64) -> Self {
        let scene = Scene::default();
        let speed = scene.px_per_s(5.0 * MPH);
        let turn = 2f64.to_radians();
        let path = putt((60.0, 120.0), 0.7, (speed * turn.cos(), speed * turn.sin()));
        let pictures = (0..(seconds * FPS) as u32)
            .map(|i| {
                let t = f64::from(i) / FPS;
                Picture {
                    t_ns: (t * 1e9) as u64 + 1,
                    width: scene.width,
                    height: scene.height,
                    rgb: scene.render(t, &path),
                }
            })
            .collect();
        Self {
            pictures,
            now_ns: 0,
            polled: Vec::new(),
        }
    }
}

impl Feed for Fake {
    fn poll(&mut self, wanted: bool) -> Result<Vec<Picture>, Error> {
        self.polled.push(wanted);
        let Some(picture) = self.pictures.pop_front() else {
            return Err(Error::Lost("unplugged".into()));
        };
        self.now_ns = picture.t_ns;
        Ok(if wanted { vec![picture] } else { Vec::new() })
    }
    fn now_ns(&self) -> u64 {
        self.now_ns
    }
    fn id(&self) -> String {
        "fake-camera".into()
    }
    fn name(&self) -> String {
        "Fake Camera".into()
    }
    fn mode(&self) -> String {
        "320x240@60".into()
    }
}

/// Step a session over `feed` until the feed ends; every event, and the
/// error that ended it.
fn run(
    feed: Fake,
    hints: TurnHints,
    mid: impl Fn(usize, &mut PuttSession, &mut Events<'_>),
) -> (Vec<DeviceEvent>, Error) {
    let driver = WebcamPutt::new(Config::default()).unwrap();
    let mut session = driver.session(Box::new(feed), hints);
    let mut events = Vec::new();
    let flags = HostFlags::new();
    let mut sink = |event| events.push(event);
    let mut out = Events::new(&mut sink, &flags);
    let mut step = 0;
    let error = loop {
        mid(step, &mut session, &mut out);
        step += 1;
        if let Err(error) = session.step(Instant::now(), &mut out) {
            break error;
        }
    };
    (events, error)
}

fn putting() -> TurnHints {
    TurnHints::default().with_mode(Mode::Putting)
}

fn telemetry(events: &[DeviceEvent], key: &str) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            DeviceEvent::StatusChange(StatusChange::Telemetry(map)) => map.get(key).cloned(),
            _ => None,
        })
        .collect()
}

fn blockers(events: &[DeviceEvent]) -> Vec<bool> {
    events
        .iter()
        .filter_map(|e| match e {
            DeviceEvent::StatusChange(StatusChange::Blockers(list)) => Some(list.is_empty()),
            _ => None,
        })
        .collect()
}

fn kinds(events: &[DeviceEvent]) -> Vec<&'static str> {
    events
        .iter()
        .filter_map(|e| match e {
            DeviceEvent::Frp(FrpBody::ShotTrigger(_)) => Some("trigger"),
            DeviceEvent::Frp(FrpBody::ShotLaunch(_)) => Some("launch"),
            DeviceEvent::Frp(FrpBody::ShotFinished(_)) => Some("finished"),
            DeviceEvent::Frp(FrpBody::BusAlert(_)) => Some("alert"),
            DeviceEvent::Frp(_) => Some("other"),
            _ => None,
        })
        .collect()
}

#[test]
fn a_putt_in_putting_mode_is_one_shot() {
    let (events, error) = run(Fake::putt(1.2), putting(), |_, _, _| {});
    assert!(matches!(error, Error::Lost(_)));
    assert_eq!(kinds(&events), ["trigger", "launch", "finished"]);
    let launch = events
        .iter()
        .find_map(|e| match e {
            DeviceEvent::Frp(FrpBody::ShotLaunch(shot)) => Some(shot.launch.clone()),
            _ => None,
        })
        .unwrap();
    let Some(Velocity::MetersPerSecond(speed)) = launch.launch_speed else {
        panic!("{launch:?}");
    };
    assert!((speed / MPH / 5.0 - 1.0).abs() < 0.05, "{speed}");
    assert!(
        (launch.launch_azimuth.unwrap() - 2.0).abs() < 0.5,
        "{launch:?}"
    );
    assert_eq!(launch.launch_elevation, None);
    assert_eq!(launch.total_spin_rpm, None);
    // Ready while the ball lies still, not once it is putted.
    assert_eq!(blockers(&events), [true, false]);
    assert_eq!(
        telemetry(&events, "ball"),
        ["seen", "ready", "seen", "none"]
    );
    assert_eq!(telemetry(&events, "camera"), ["Fake Camera"]);
    assert_eq!(telemetry(&events, "mode"), ["320x240@60"]);
    assert_eq!(telemetry(&events, "fps"), ["60"]);
    assert_eq!(telemetry(&events, "last_misread"), ["none"]);
    assert_eq!(telemetry(&events, "scale").len(), 1);
}

#[test]
fn nothing_is_seen_outside_putting_mode() {
    for hints in [
        TurnHints::default(),
        TurnHints::default().with_mode(Mode::Full),
    ] {
        let (events, _) = run(Fake::putt(1.2), hints, |_, _, _| {});
        assert_eq!(kinds(&events), [] as [&str; 0]);
        assert_eq!(blockers(&events), [] as [bool; 0]);
        assert_eq!(telemetry(&events, "ball"), ["waiting for putting mode"]);
    }
}

#[test]
fn leaving_putting_mode_drops_the_ball_and_coming_back_needs_it_at_rest_again() {
    // Armed at 0.4 s (step 24); the mode leaves at step 30 and is back at
    // step 36, 0.1 s before the strike: too late for the ball to rest.
    let (events, _) = run(Fake::putt(1.2), putting(), |step, session, out| {
        if step == 30 {
            session
                .hints(&TurnHints::default().with_mode(Mode::Full), out)
                .unwrap();
        } else if step == 36 {
            session.hints(&putting(), out).unwrap();
        }
    });
    assert_eq!(kinds(&events), [] as [&str; 0]);
    assert_eq!(blockers(&events), [true, false]);
}

#[test]
fn held_shots_are_not_sent() {
    let driver = WebcamPutt::new(Config::default()).unwrap();
    let mut session = driver.session(Box::new(Fake::putt(1.2)), putting());
    let mut events = Vec::new();
    let flags = HostFlags::new();
    flags.set_shots_allowed(false);
    let mut sink = |event| events.push(event);
    let mut out = Events::new(&mut sink, &flags);
    while session.step(Instant::now(), &mut out).is_ok() {}
    assert_eq!(kinds(&events), [] as [&str; 0]);
}

#[test]
fn a_slow_camera_is_said_once() {
    let mut feed = Fake::putt(3.0);
    // Every second frame: 30 fps.
    feed.pictures = feed.pictures.into_iter().step_by(2).collect();
    let (events, _) = run(feed, putting(), |_, _, _| {});
    assert_eq!(telemetry(&events, "fps"), ["30"]);
    assert_eq!(kinds(&events).iter().filter(|k| **k == "alert").count(), 1);
}

#[test]
fn the_driver_declares_a_putting_monitor() {
    let info = WebcamPutt::info(&Config::default());
    assert_eq!(info.kind, KIND);
    assert_eq!(info.fixed_mode, Some(Mode::Putting));
    assert!(
        WebcamPutt::new(Config {
            mode: "fast".into(),
            ..Config::default()
        })
        .is_err()
    );
}
