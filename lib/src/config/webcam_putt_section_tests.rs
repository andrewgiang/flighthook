//! Tests of the config: webcam_putt section.

use super::*;

/// A default section writes only its name; every driver field is flat in
/// the section and reads back.
#[test]
fn a_webcam_putt_section_is_one_flat_table() {
    assert_eq!(
        serde_json::to_string(&WebcamPuttSection::default()).unwrap(),
        r#"{"name":"Webcam Putting"}"#
    );
    let json = r#"{"name":"Mat","camera":"cam-1","mode":"640x480@60","aim":"up","aim_offset_deg":-2.5,"mirrored":true,"mm_per_px":1.1}"#;
    let section: WebcamPuttSection = serde_json::from_str(json).unwrap();
    assert_eq!(section.driver.camera(), Some("cam-1"));
    assert_eq!(section.driver.aim, crate::WebcamPuttTarget::Up);
    assert!(section.enabled);
    assert_eq!(
        serde_json::to_value(&section).unwrap(),
        serde_json::from_str::<serde_json::Value>(json).unwrap()
    );
}

/// The driver refuses a mode it cannot read and values out of range, and
/// the card and field are named; a save that keeps a refused value is not
/// refused.
#[test]
fn refused_settings_name_the_card_and_field() {
    let mut config = FlighthookConfig::default();
    config
        .webcam_putt
        .insert("0".into(), WebcamPuttSection::default());
    assert_eq!(config.device_error(), None);
    config.webcam_putt.get_mut("0").unwrap().driver.mode = "fast".into();
    let error = config.device_error().expect("refused");
    assert!(error.starts_with("webcam_putt.0: mode: "), "{error}");
    let saved = config.clone();
    config.webcam_putt.get_mut("0").unwrap().name = "Renamed".into();
    assert_eq!(config.changed_device_error(&saved), None);
    config
        .webcam_putt
        .get_mut("0")
        .unwrap()
        .driver
        .aim_offset_deg = 90.0;
    assert!(config.changed_device_error(&saved).is_some());
}

/// The card makes the Shot Type picker available (it looks only in putting
/// mode), and dates its putts at the strike.
#[test]
fn the_card_takes_the_shot_type_and_needs_no_impact_lead() {
    let mut config = FlighthookConfig::default();
    assert!(!config.shot_type_available());
    config
        .webcam_putt
        .insert("0".into(), WebcamPuttSection::default());
    assert!(config.shot_type_available());
    assert_eq!(impact_lead_default_s("webcam_putt"), Some(0.0));
}
