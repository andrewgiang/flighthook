//! The webcam putting card's settings (feature `config`): which camera, its
//! video mode, and where the target is in its picture. There is no color or
//! light setting: the tracker measures both from the picture.

use flightrelay::config::{ConfigError, DriverConfig, is_default};
use serde::{Deserialize, Serialize};

use crate::{Aim, Settings};

/// The side of the picture the target is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    #[default]
    Right,
    Left,
    Up,
    Down,
}

impl Target {
    pub const ALL: [Self; 4] = [Self::Right, Self::Left, Self::Up, Self::Down];

    /// The value in the config file.
    pub fn code(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Left => "left",
            Self::Up => "up",
            Self::Down => "down",
        }
    }

    /// The angle of this side in the picture, degrees from +x toward +y.
    fn degrees(self) -> f64 {
        match self {
            Self::Right => 0.0,
            Self::Down => 90.0,
            Self::Left => 180.0,
            Self::Up => 270.0,
        }
    }
}

/// A video mode: `auto`, or a size and frame rate as `640x480@60`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VideoMode {
    /// The fastest mode at least 640 pixels wide, at its smallest size.
    Auto,
    Exact {
        width: u32,
        height: u32,
        fps: f64,
    },
}

impl VideoMode {
    /// Read a `mode` value; `None` when it is neither `auto` nor
    /// `<width>x<height>@<fps>`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() || text.eq_ignore_ascii_case("auto") {
            return Some(Self::Auto);
        }
        let (size, fps) = text.split_once('@')?;
        let (width, height) = size.split_once(['x', 'X'])?;
        let (width, height) = (width.trim().parse().ok()?, height.trim().parse().ok()?);
        let fps: f64 = fps.trim().parse().ok()?;
        (width > 0 && height > 0 && fps.is_finite() && fps > 0.0).then_some(Self::Exact {
            width,
            height,
            fps,
        })
    }
}

fn auto() -> String {
    "auto".to_owned()
}

fn is_auto(mode: &String) -> bool {
    flightrelay::config::is_default_value(mode, &auto())
}

/// The settings of one webcam putting card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The camera's id (as the camera list gives it). Unset uses the only
    /// camera there is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    /// The video mode: `auto` or e.g. `640x480@60`.
    #[serde(skip_serializing_if = "is_auto")]
    pub mode: String,
    /// The side of the picture the target is on.
    #[serde(skip_serializing_if = "is_default")]
    pub aim: Target,
    /// Degrees the aim line is turned from that side, clockwise in the
    /// picture, -45 to 45: what a camera mounted askew is off by.
    #[serde(skip_serializing_if = "is_default")]
    pub aim_offset_deg: f64,
    /// The camera's picture is mirrored.
    #[serde(skip_serializing_if = "is_default")]
    pub mirrored: bool,
    /// Millimeters per pixel at the mat, 0.05 to 20, when measured by hand.
    /// Unset takes the scale from the ball's size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mm_per_px: Option<f64>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            camera: None,
            mode: auto(),
            aim: Target::default(),
            aim_offset_deg: 0.0,
            mirrored: false,
            mm_per_px: None,
        }
    }
}

impl Config {
    /// The camera named, if one is.
    pub fn camera(&self) -> Option<&str> {
        self.camera
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
    }

    /// The tracker's settings.
    pub fn settings(&self) -> Settings {
        let turn = (self.aim.degrees() + self.aim_offset_deg).to_radians();
        Settings {
            aim: Aim::through((0.0, 0.0), (turn.cos(), turn.sin())),
            mirrored: self.mirrored,
            mm_per_px: self.mm_per_px,
            region: None,
        }
    }
}

impl DriverConfig for Config {
    fn validate(&self) -> Result<(), ConfigError> {
        if VideoMode::parse(&self.mode).is_none() {
            return Err(ConfigError::field(
                "mode",
                "must be auto or a mode like 640x480@60",
            ));
        }
        if !(-45.0..=45.0).contains(&self.aim_offset_deg) {
            return Err(ConfigError::field("aim_offset_deg", "must be -45 to 45"));
        }
        if self
            .mm_per_px
            .is_some_and(|scale| !(0.05..=20.0).contains(&scale))
        {
            return Err(ConfigError::field("mm_per_px", "must be 0.05 to 20"));
        }
        Ok(())
    }

    /// The camera and its mode need a new session; the rest applies to the
    /// next frame.
    fn restart_needed(old: &Self, new: &Self) -> bool {
        old.camera() != new.camera() || VideoMode::parse(&old.mode) != VideoMode::parse(&new.mode)
    }

    fn example() -> Self {
        Self {
            camera: Some(String::new()),
            mm_per_px: Some(1.0),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_config_is_an_empty_table() {
        assert_eq!(serde_json::to_string(&Config::default()).unwrap(), "{}");
        assert_eq!(toml::from_str::<Config>("").unwrap(), Config::default());
        Config::default().validate().unwrap();
    }

    #[test]
    fn modes_are_read_and_refused() {
        assert_eq!(VideoMode::parse("auto"), Some(VideoMode::Auto));
        assert_eq!(
            VideoMode::parse("640x480@60"),
            Some(VideoMode::Exact {
                width: 640,
                height: 480,
                fps: 60.0
            })
        );
        for bad in ["640x480", "fast", "0x0@30", "640x480@0"] {
            let config = Config {
                mode: bad.into(),
                ..Config::default()
            };
            assert_eq!(
                config.validate().unwrap_err().to_string(),
                "mode: must be auto or a mode like 640x480@60",
                "{bad}"
            );
        }
    }

    #[test]
    fn ranges_are_checked() {
        let config = Config {
            aim_offset_deg: 46.0,
            ..Config::default()
        };
        assert!(config.validate().is_err());
        let config = Config {
            mm_per_px: Some(0.0),
            ..Config::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn only_the_camera_and_its_mode_need_a_restart() {
        let base = Config::default();
        let aimed = Config {
            aim: Target::Up,
            aim_offset_deg: 2.0,
            mirrored: true,
            ..base.clone()
        };
        assert!(!Config::restart_needed(&base, &aimed));
        assert!(Config::restart_needed(
            &base,
            &Config {
                mode: "640x480@30".into(),
                ..base.clone()
            }
        ));
        assert!(Config::restart_needed(
            &base,
            &Config {
                camera: Some("cam".into()),
                ..base.clone()
            }
        ));
        assert!(!Config::restart_needed(
            &base,
            &Config {
                mode: "AUTO".into(),
                ..base.clone()
            }
        ));
    }

    #[test]
    fn the_aim_line_turns_with_the_side_and_the_offset() {
        let aim = Config {
            aim: Target::Up,
            ..Config::default()
        }
        .settings()
        .aim;
        assert!(aim.dx.abs() < 1e-9 && (aim.dy + 1.0).abs() < 1e-9);
        let aim = Config {
            aim_offset_deg: 90.0,
            ..Config::default()
        }
        .settings()
        .aim;
        assert!(aim.dx.abs() < 1e-9 && (aim.dy - 1.0).abs() < 1e-9);
    }
}
