//! The Webcam Putting card's settings: every setting of its driver is a
//! field on the card, checked with the driver's own validation. There is no
//! color or light field: the tracker measures both from the picture.

use flighthook::{CameraSection, WebcamPuttConfig, WebcamPuttTarget};

use super::{
    CameraList, DeviceFormEntry, TEXT_EDIT_MARGIN, camera_choice_label, field_error, field_hint,
    field_indent, field_label, format_distance_value,
};
use crate::panels::devices;
use crate::theme;

/// The fields as shown; the numbers as typed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WebcamPuttForm {
    /// The camera's id; blank is the only camera.
    pub(crate) camera: String,
    pub(crate) mode: String,
    pub(crate) aim: WebcamPuttTarget,
    pub(crate) aim_offset: String,
    pub(crate) mirrored: bool,
    /// Blank takes the scale from the ball's size.
    pub(crate) mm_per_px: String,
}

impl Default for WebcamPuttForm {
    /// A new card's fields.
    fn default() -> Self {
        Self::new(&WebcamPuttConfig::default())
    }
}

/// What a number field holds: unset (blank), a number, or text.
fn number(text: &str) -> Result<Option<f64>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<f64>().map(Some).map_err(|_| ())
}

impl WebcamPuttForm {
    /// The fields of settings `loaded`.
    pub(crate) fn new(loaded: &WebcamPuttConfig) -> Self {
        Self {
            camera: loaded.camera().unwrap_or_default().to_owned(),
            mode: loaded.mode.clone(),
            aim: loaded.aim,
            aim_offset: if loaded.aim_offset_deg == 0.0 {
                String::new()
            } else {
                format_distance_value(loaded.aim_offset_deg)
            },
            mirrored: loaded.mirrored,
            mm_per_px: loaded
                .mm_per_px
                .map(format_distance_value)
                .unwrap_or_default(),
        }
    }

    /// The driver's settings from the fields. A number that is not one is
    /// left unset ([`unparsable`](Self::unparsable) refuses it).
    pub(crate) fn config(&self) -> WebcamPuttConfig {
        let camera = self.camera.trim();
        WebcamPuttConfig {
            camera: (!camera.is_empty()).then(|| camera.to_owned()),
            mode: self.mode.clone(),
            aim: self.aim,
            aim_offset_deg: number(&self.aim_offset).ok().flatten().unwrap_or(0.0),
            mirrored: self.mirrored,
            mm_per_px: number(&self.mm_per_px).ok().flatten(),
        }
    }

    /// The first number field that holds text that is not a number, as
    /// `"<field>: not a number"`.
    pub(crate) fn unparsable(&self) -> Option<String> {
        [
            ("aim_offset_deg", &self.aim_offset),
            ("mm_per_px", &self.mm_per_px),
        ]
        .into_iter()
        .find(|(_, text)| number(text).is_err())
        .map(|(field, _)| format!("{field}: not a number"))
    }
}

fn target_label(target: WebcamPuttTarget) -> &'static str {
    match target {
        WebcamPuttTarget::Right => "Right of the picture",
        WebcamPuttTarget::Left => "Left of the picture",
        WebcamPuttTarget::Up => "Top of the picture",
        WebcamPuttTarget::Down => "Bottom of the picture",
    }
}

fn mode_label(mode: &str) -> String {
    if mode.trim().is_empty() || mode.eq_ignore_ascii_case(CameraSection::AUTO_MODE) {
        "Auto (fastest)".to_owned()
    } else {
        mode.replace('x', "×").replace('@', " @ ")
    }
}

/// The Webcam Putting fields: Camera, Video mode, Target, Aim offset,
/// Mirrored and Scale. Returns whether the camera list was asked to refresh.
pub(super) fn fields(
    ui: &mut egui::Ui,
    dev: &mut DeviceFormEntry,
    cameras: &CameraList,
    field_width: f32,
    wide: f32,
) -> bool {
    let own = format!("{}.{}", dev.monitor_type, dev.id);
    let id = dev.id.clone();
    let mut form = dev.webcam_putt_form().clone();
    let before = form.clone();
    let mut refresh = false;
    // The test pattern is a generated picture with no ball in it.
    let entries: Vec<_> = cameras
        .list
        .as_ref()
        .map_or(&[][..], |l| &l.cameras)
        .iter()
        .filter(|e| e.id != CameraSection::TEST_PATTERN)
        .collect();
    let picked = entries.iter().find(|e| e.id == form.camera).copied();

    ui.horizontal(|ui| {
        field_label(ui, "Camera:").on_hover_text(
            "The camera above the putting mat, looking straight down. \"The only camera\" \
             uses whichever camera is connected; pick one when there are several.",
        );
        let shown = match picked {
            Some(e) => e.name.clone(),
            None if form.camera.is_empty() => "The only camera".to_owned(),
            None => format!("{} (not connected)", form.camera),
        };
        let combo = egui::ComboBox::from_id_salt(format!("webcam_putt_camera_{id}"))
            .selected_text(shown)
            .width(field_width)
            .truncate()
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(form.camera.is_empty(), "The only camera")
                    .clicked()
                {
                    form.camera.clear();
                    form.mode = CameraSection::AUTO_MODE.to_owned();
                }
                for entry in &entries {
                    let label = camera_choice_label(entry, &own);
                    if ui
                        .selectable_label(entry.id == form.camera, label)
                        .clicked()
                        && entry.id != form.camera
                    {
                        form.camera.clone_from(&entry.id);
                        if !entry.modes.contains(&form.mode) {
                            form.mode = CameraSection::AUTO_MODE.to_owned();
                        }
                    }
                }
            });
        devices::mark(ui, || format!("webcam_putt_camera:{own}"), &combo.response);
        if cameras.loading {
            ui.spinner();
        } else {
            let again = theme::icon(ui, theme::Icon::Refresh, 20.0, theme::ACCENT, true)
                .on_hover_text("Look for cameras again");
            refresh = again.clicked();
        }
    });
    if let Some(user) = picked.and_then(|e| e.in_use_by.as_deref()) {
        field_error(
            ui,
            &format!("{user} records from this camera; a camera serves one card at a time"),
        );
    }

    ui.horizontal(|ui| {
        field_label(ui, "Video mode:").on_hover_text(
            "Auto takes the camera's fastest mode at least 640 pixels wide, at its \
             smallest size: a putt is in view for a few frames, so speed counts most. \
             60 frames per second or more is best.",
        );
        let mut modes = vec![CameraSection::AUTO_MODE.to_owned()];
        modes.extend(picked.map(|e| e.modes.clone()).unwrap_or_default());
        if !modes.contains(&form.mode) {
            modes.push(form.mode.clone());
        }
        let combo = egui::ComboBox::from_id_salt(format!("webcam_putt_mode_{id}"))
            .selected_text(mode_label(&form.mode))
            .width(wide)
            .show_ui(ui, |ui| {
                for mode in &modes {
                    if ui
                        .selectable_label(form.mode == *mode, mode_label(mode))
                        .clicked()
                    {
                        form.mode.clone_from(mode);
                    }
                }
            });
        devices::mark(ui, || format!("webcam_putt_mode:{own}"), &combo.response);
    });

    ui.horizontal(|ui| {
        field_label(ui, "Target:").on_hover_text(
            "The side of the camera's picture the putts roll toward. It belongs to the \
             room, not to the golfer's hand.",
        );
        let combo = egui::ComboBox::from_id_salt(format!("webcam_putt_aim_{id}"))
            .selected_text(target_label(form.aim))
            .width(wide)
            .show_ui(ui, |ui| {
                for target in WebcamPuttTarget::ALL {
                    if ui
                        .selectable_label(form.aim == target, target_label(target))
                        .clicked()
                    {
                        form.aim = target;
                    }
                }
            });
        devices::mark(ui, || format!("webcam_putt_aim:{own}"), &combo.response);
    });

    ui.horizontal(|ui| {
        field_label(ui, "Aim offset:").on_hover_text(
            "Degrees the target line is turned from that side, clockwise in the picture, \
             -45 to 45: what a camera mounted askew is off by. If straight putts read \
             2° right, enter 2.",
        );
        let field = ui.add(
            egui::TextEdit::singleline(&mut form.aim_offset)
                .desired_width(wide - TEXT_EDIT_MARGIN)
                .hint_text("0"),
        );
        devices::mark(ui, || format!("webcam_putt_aim_offset:{own}"), &field);
        ui.label("°");
    });

    ui.horizontal(|ui| {
        field_indent(ui);
        let check = ui
            .checkbox(&mut form.mirrored, "Mirrored picture")
            .on_hover_text(
                "The camera's picture is mirrored (left and right swapped), as some webcams \
             show it.",
            );
        devices::mark(ui, || format!("webcam_putt_mirrored:{own}"), &check);
    });

    ui.horizontal(|ui| {
        field_label(ui, "Scale:").on_hover_text(
            "Millimeters per pixel at the mat, 0.05 to 20. Leave it blank: the card \
             measures it from the ball's size every time a ball comes to rest. Set it \
             only when speeds read off: a length on the mat in mm, divided by its length \
             in the picture in pixels.",
        );
        let field = ui.add(
            egui::TextEdit::singleline(&mut form.mm_per_px)
                .desired_width(wide - TEXT_EDIT_MARGIN)
                .hint_text("from the ball"),
        );
        devices::mark(ui, || format!("webcam_putt_scale:{own}"), &field);
        ui.label("mm/px");
    });
    field_hint(
        ui,
        "No color or light setup: the card learns the mat and the ball from the picture. \
         It looks for putts only while the mode is Putting.",
    );

    if form != before {
        *dev.webcam_putt_form() = form;
        dev.dirty = true;
    }
    refresh
}
