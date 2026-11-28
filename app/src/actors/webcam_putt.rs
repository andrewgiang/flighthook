//! The Webcam Putting card (alpha): flighthook-putting's driver
//! ([`WebcamPutt`]) on [`DriverActor`].
//!
//! The driver owns the camera: it opens the one the card's `camera` setting
//! names (or the only one there is), follows the ball in its frames, and
//! turns every putt into a putter shot (ball speed and launch direction,
//! dated at the strike). It measures the mat's and the ball's colors from
//! the picture, so the card has no color or light settings. It looks only
//! while the turn's mode is putting: outside it the card is not ready and
//! nothing that passes the camera is a shot. Putts are simulated in putting
//! mode whatever the game's mode is (the driver's fixed mode). The aim, the
//! mirror and the scale apply to the next frame; a change of `camera` or
//! `mode` restarts the card. A camera is opened by one program at a time,
//! so a new instance waits for the old one to close (the driver is
//! exclusive).
//!
//! The card adds its section ([`WebcamPuttSection`]) and its shot source.

use flighthook::WebcamPuttSection;
use flighthook_putting::driver::WebcamPutt;

use crate::actors::driver::{DriverActor, Hooks};
use crate::actors::provenance::ShotSource;

/// The Webcam Putting card: nothing to add to its driver.
#[derive(Debug, Default)]
pub struct WebcamPuttHooks;

impl Hooks<WebcamPutt> for WebcamPuttHooks {
    type Section = WebcamPuttSection;
    const SOURCE: Option<ShotSource> = Some(ShotSource::WebcamPutt);
}

/// The Webcam Putting actor (`webcam_putt.N`).
pub type WebcamPuttActor = DriverActor<WebcamPutt, WebcamPuttHooks>;
