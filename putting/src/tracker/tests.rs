use super::*;
use crate::synth::{Scene, putt};

const MPH: f64 = 0.447_04;
/// Where the ball rests and when it is struck in these tests.
const SPOT: (f64, f64) = (60.3, 120.6);
const HIT_S: f64 = 0.7013;

/// Run `seconds` of `scene` at `fps` through a tracker; the events.
fn run(
    scene: &Scene,
    settings: Settings,
    fps: f64,
    seconds: f64,
    path: &dyn Fn(f64) -> Option<(f64, f64)>,
) -> Vec<Event> {
    let mut tracker = Tracker::new(settings);
    let frames = (seconds * fps) as u32;
    (0..frames)
        .filter_map(|i| {
            let t = f64::from(i) / fps;
            let rgb = scene.render(t, path);
            let frame = Frame::new((t * 1e9) as u64, scene.width, scene.height, &rgb).unwrap();
            tracker.step(&frame)
        })
        .collect()
}

/// A putt of `mph` and `degrees` right of the picture's +x, from [`SPOT`].
fn stroke(scene: &Scene, mph: f64, degrees: f64) -> impl Fn(f64) -> Option<(f64, f64)> {
    let speed = scene.px_per_s(mph * MPH);
    let turn = degrees.to_radians();
    putt(SPOT, HIT_S, (speed * turn.cos(), speed * turn.sin()))
}

/// The one putt of a run that armed and then putted.
fn the_putt(events: &[Event]) -> Putt {
    match events {
        [Event::Armed { .. }, Event::Putt(putt)] => *putt,
        other => panic!("expected armed, then a putt: {other:?}"),
    }
}

fn assert_putt(putt: &Putt, mph: f64, degrees: f64, within: f64) {
    let got = putt.speed_mps / MPH;
    assert!(
        (got / mph - 1.0).abs() <= within,
        "speed {got:.2} mph, expected {mph}: {putt:?}"
    );
    assert!(
        (putt.direction_deg - degrees).abs() <= 0.5,
        "direction {:.2}, expected {degrees}: {putt:?}",
        putt.direction_deg
    );
}

#[test]
fn a_still_ball_arms_once() {
    let scene = Scene::default();
    let events = run(&scene, Settings::default(), 60.0, 1.5, &|_| Some(SPOT));
    let [Event::Armed { ball, contrast }] = events.as_slice() else {
        panic!("expected one armed: {events:?}");
    };
    assert!(
        (ball.x - SPOT.0).abs() < 0.5 && (ball.y - SPOT.1).abs() < 0.5,
        "{ball:?}"
    );
    assert!((ball.radius - scene.radius).abs() < 0.7, "{ball:?}");
    assert!(*contrast > 2.0, "{contrast}");
}

#[test]
fn a_putt_is_measured_with_no_setup() {
    let scene = Scene::default();
    for (mph, degrees, fps) in [
        (5.0, 3.0, 60.0),
        (2.0, -4.0, 60.0),
        (12.0, 1.0, 120.0),
        (6.0, -2.0, 30.0),
    ] {
        let events = run(
            &scene,
            Settings::default(),
            fps,
            1.2,
            &stroke(&scene, mph, degrees),
        );
        assert_putt(&the_putt(&events), mph, degrees, 0.05);
    }
}

#[test]
fn the_scale_given_by_hand_is_used() {
    let scene = Scene::default();
    let settings = Settings {
        mm_per_px: Some(scene.mm_per_px()),
        ..Settings::default()
    };
    let putt = the_putt(&run(&scene, settings, 60.0, 1.2, &stroke(&scene, 5.0, 0.0)));
    assert_putt(&putt, 5.0, 0.0, 0.02);
    assert_eq!(putt.mm_per_px, scene.mm_per_px());
}

/// The same putt reads the same whatever the ball, the mat and the light,
/// with the same (default) settings.
#[test]
fn light_ball_and_mat_need_no_calibration() {
    let base = Scene::default();
    let scenes = [
        (
            "white ball",
            Scene {
                ball: [240, 240, 236],
                ..base.clone()
            },
        ),
        (
            "orange ball",
            Scene {
                ball: [240, 120, 30],
                ..base.clone()
            },
        ),
        (
            "pink ball",
            Scene {
                ball: [235, 80, 160],
                ..base.clone()
            },
        ),
        (
            "white on gray",
            Scene {
                ball: [235, 235, 235],
                mat: [90, 92, 95],
                ..base.clone()
            },
        ),
        (
            "white on blue",
            Scene {
                ball: [235, 235, 235],
                mat: [30, 60, 140],
                ..base.clone()
            },
        ),
        (
            "dim room",
            Scene {
                gain: 0.35,
                ..base.clone()
            },
        ),
        (
            "dim room, white",
            Scene {
                gain: 0.35,
                ball: [240, 240, 236],
                ..base.clone()
            },
        ),
        (
            "uneven light",
            Scene {
                falloff: 0.6,
                ..base.clone()
            },
        ),
        (
            "uneven light, white",
            Scene {
                falloff: 0.6,
                ball: [240, 240, 236],
                ..base.clone()
            },
        ),
        (
            "shadow on the path",
            Scene {
                shadow: Some((120, 200)),
                ..base.clone()
            },
        ),
        (
            "shadow on the ball",
            Scene {
                shadow: Some((30, 110)),
                ..base.clone()
            },
        ),
        (
            "noisy sensor",
            Scene {
                noise: 12,
                gain: 0.5,
                ..base.clone()
            },
        ),
    ];
    for (name, scene) in scenes {
        let events = run(
            &scene,
            Settings::default(),
            60.0,
            1.2,
            &stroke(&scene, 5.0, 2.0),
        );
        let putt = match events.as_slice() {
            [Event::Armed { .. }, Event::Putt(putt)] => *putt,
            other => panic!("{name}: expected armed, then a putt: {other:?}"),
        };
        let mph = putt.speed_mps / MPH;
        assert!(
            (mph / 5.0 - 1.0).abs() <= 0.06,
            "{name}: {mph:.2} mph: {putt:?}"
        );
        assert!((putt.direction_deg - 2.0).abs() <= 0.6, "{name}: {putt:?}");
    }
}

#[test]
fn a_long_exposure_still_measures_and_reports_its_blur() {
    let sharp = Scene::default();
    let slow = Scene {
        exposure_s: 1.0 / 30.0,
        ..Scene::default()
    };
    let putt = the_putt(&run(
        &slow,
        Settings::default(),
        30.0,
        1.2,
        &stroke(&slow, 4.0, 2.0),
    ));
    assert_putt(&putt, 4.0, 2.0, 0.06);
    assert!(putt.blur > 0.25, "{putt:?}");
    let putt = the_putt(&run(
        &sharp,
        Settings::default(),
        60.0,
        1.2,
        &stroke(&sharp, 4.0, 2.0),
    ));
    assert!(putt.blur < 0.15, "{putt:?}");
}

#[test]
fn the_putt_is_dated_at_the_strike() {
    let scene = Scene::default();
    let putt = the_putt(&run(
        &scene,
        Settings::default(),
        60.0,
        1.2,
        &stroke(&scene, 5.0, 0.0),
    ));
    let off_ms = (putt.t_ns as f64 / 1e6 - HIT_S * 1e3).abs();
    assert!(off_ms < 8.0, "{off_ms} ms from the strike");
}

#[test]
fn the_aim_line_and_a_mirrored_picture_turn_the_direction() {
    let scene = Scene::default();
    let path = stroke(&scene, 5.0, 10.0);
    let read = |settings| the_putt(&run(&scene, settings, 60.0, 1.2, &path)).direction_deg;
    assert!((read(Settings::default()) - 10.0).abs() < 0.5);
    let mirrored = Settings {
        mirrored: true,
        ..Settings::default()
    };
    assert!((read(mirrored) + 10.0).abs() < 0.5);
    // An aim line 10 degrees toward +y is the line the ball took.
    let turn = 10f64.to_radians();
    let aim = Aim::through((0.0, 0.0), (turn.cos(), turn.sin()));
    assert!(
        read(Settings {
            aim,
            ..Settings::default()
        })
        .abs()
            < 0.5
    );
}

#[test]
fn a_putt_up_the_picture_reads_with_the_aim_up() {
    let scene = Scene::default();
    let speed = scene.px_per_s(3.0 * MPH);
    let path = putt((160.0, 200.0), HIT_S, (0.0, -speed));
    let settings = Settings {
        aim: Aim::UP,
        ..Settings::default()
    };
    assert_putt(
        &the_putt(&run(&scene, settings, 60.0, 1.2, &path)),
        3.0,
        0.0,
        0.05,
    );
}

#[test]
fn what_is_not_a_putt_is_a_misread() {
    let scene = Scene::default();
    let read = |mph, degrees, fps, seconds| {
        let events = run(
            &scene,
            Settings::default(),
            fps,
            seconds,
            &stroke(&scene, mph, degrees),
        );
        match events.as_slice() {
            [Event::Armed { .. }, Event::Misread(misread), ..] => *misread,
            other => panic!("expected armed, then a misread: {other:?}"),
        }
    };
    assert!(matches!(read(0.2, 0.0, 60.0, 2.0), Misread::TooSlow(_)));
    assert!(matches!(read(5.0, 55.0, 60.0, 1.2), Misread::OffLine(_)));
    let fast = Scene {
        exposure_s: 1.0 / 2000.0,
        ..Scene::default()
    };
    let events = run(
        &fast,
        Settings::default(),
        240.0,
        1.0,
        &stroke(&fast, 32.0, 0.0),
    );
    assert!(
        matches!(events[1], Event::Misread(Misread::TooFast(_))),
        "{events:?}"
    );
}

#[test]
fn a_ball_rolling_through_is_nothing() {
    let scene = Scene::default();
    let speed = scene.px_per_s(3.0 * MPH);
    let path = putt((-40.0, 120.0), 0.2, (speed, 0.0));
    assert_eq!(run(&scene, Settings::default(), 60.0, 1.5, &path), []);
}

#[test]
fn a_ball_picked_up_disarms() {
    let scene = Scene::default();
    let path = |t: f64| (t < 0.8).then_some(SPOT);
    let events = run(&scene, Settings::default(), 60.0, 2.0, &path);
    assert!(
        matches!(events.as_slice(), [Event::Armed { .. }, Event::Disarmed]),
        "{events:?}"
    );
}

#[test]
fn the_region_leaves_the_rest_of_the_picture_out() {
    let scene = Scene::default();
    let region = Region {
        left: 160,
        top: 0,
        right: 320,
        bottom: 240,
    };
    let settings = Settings {
        region: Some(region),
        ..Settings::default()
    };
    assert_eq!(run(&scene, settings, 60.0, 1.0, &|_| Some(SPOT)), []);
}

#[test]
fn a_frame_out_of_order_is_skipped() {
    let scene = Scene::default();
    let rgb = scene.render(0.0, &|_| Some(SPOT));
    let mut tracker = Tracker::new(Settings::default());
    let mut events = Vec::new();
    for t_ns in [0, 500_000_000, 400_000_000, 500_000_000] {
        let frame = Frame::new(t_ns, scene.width, scene.height, &rgb).unwrap();
        events.push(tracker.step(&frame).is_some());
    }
    assert_eq!(events, [false, true, false, false]);
    assert!(tracker.armed());
}
