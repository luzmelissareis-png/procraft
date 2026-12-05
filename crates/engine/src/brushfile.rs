//! Brush files: a zip holding a brush's settings as a keyed archive (`Brush.archive`), a preview
//! (`QuickLook/Thumbnail.png`) and any shape and grain images of its own (`Shape.png`,
//! `Grain.png`). Read into the brush studio's controls (the keys and values
//! [`Brush::set_setting`] takes) and written back from a brush, the controls turned into the
//! file's own numbers. A set file is a zip of brushes, each in a folder of its own, with
//! `brushset.plist` giving the set's name and the folders in order.

use crate::brush::{
    BRUSH_BEHIND, Brush, Carried, GRAIN_HEIGHT, GRAIN_LINEAR_HEIGHT, Notches, PressureCurve, SIZE_CURVE,
};
use crate::document::BlendMode;
use crate::geom::Vec2;
use crate::keyed::{Archive, Builder, Object};
use crate::plist::Value;
use crate::zip::{ZipReader, ZipWriter};

/// A brush as a brush file holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct BrushFile {
    pub name: String,
    pub author: String,
    /// The studio's controls, in the order to set them (the sizes apart: see [`set_sizes`]).
    pub settings: Vec<(String, f32)>,
    /// The file's maximum size (its stamps' squares, in [`PIXELS_PER_SIZE`]).
    pub max_size: f32,
    /// The file's least size, in the same units, if it has one.
    pub min_size: Option<f32>,
    /// The shape's own fixed angle, radians.
    pub shape_angle: f32,
    /// The pressure response (points 0..1 from the left), if it isn't straight.
    pub pressure_curve: Option<Vec<Vec2>>,
    /// The pressure's own curves for the size and the opacity, if not straight.
    pub size_curve: Option<Vec<Vec2>>,
    pub opacity_curve: Option<Vec<Vec2>>,
    /// Its own pressure curves for other controls, those it has (straight ones too: a control
    /// without one doesn't follow the pressure).
    pub pressure_curves: Vec<(PressureCurve, Vec<Vec2>)>,
    pub shape: Texture,
    pub grain: Texture,
    /// What it paints a model's metalness and roughness through.
    pub metallic: Texture,
    pub roughness: Texture,
    /// Where its size and opacity sliders stand for painting, smudging, erasing and cloning
    /// (slider places 0..1), where the file says.
    pub sliders: [Option<[f32; 2]>; 4],
    /// The sliders' notches for painting, smudging and erasing.
    pub notches: Notches,
    /// Its preview (`QuickLook/Thumbnail.png`), if it has one.
    pub thumbnail: Option<Vec<u8>>,
    /// Its author's picture and signature (PNG), if it has them.
    pub author_picture: Option<Vec<u8>>,
    pub signature: Option<Vec<u8>>,
    /// A dual brush's second (in the folder `Sub01` beside it).
    pub secondary: Option<Box<BrushFile>>,
    /// The brush engine outside the app that draws it, and its data for it (see
    /// [`crate::brush::OutsideBrush`]), in the folder `Engine`: other apps pass it over.
    pub engine: Option<(String, Vec<u8>)>,
    /// What the file held that couldn't be taken (an image past the limits or damaged, a dual
    /// brush that wouldn't read): the brush goes without it, and says so.
    pub problems: Vec<Problem>,
    /// The names of the settings the file holds that nothing here reads and that couldn't be kept
    /// either (not a plain value, or past [`Carried`]'s limits): an app that made the file knows
    /// more than this one draws, and these go no further than the report.
    pub unread: Vec<String>,
    /// The settings the file holds that no control here is for, as the file had them: drawn with
    /// nothing, and written out again with the brush.
    pub carried: Vec<(String, Carried)>,
}

/// Why a brush's files couldn't be read as a brush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A set's list names the folder, but the file holds no `Brush.archive` there.
    Missing,
    /// The name isn't one a folder of a file may have (empty, a way up out of it, a path from the
    /// root, or a very long one).
    Name,
    /// The file claims more than a brush's settings (or an image) take: not read.
    TooLarge,
    /// It can't be unpacked: damaged, or packed some way that isn't read.
    Damaged,
    /// It unpacks, but isn't the keyed archive of a brush.
    NotABrush,
    /// Reading it stopped without a result (a fault in the reader, not in the file).
    Stopped,
}

impl Failure {
    /// What went wrong, in words.
    pub fn text(self) -> &'static str {
        match self {
            Failure::Missing => "the file has no Brush.archive for it",
            Failure::Name => "its folder's name isn't one a file may hold",
            Failure::TooLarge => "it is larger than a brush's files are read at",
            Failure::Damaged => "it is damaged or can't be unpacked",
            Failure::NotABrush => "it isn't a brush's archive",
            Failure::Stopped => "reading it stopped unexpectedly",
        }
    }
}

/// The kinds of image a brush file keeps beside its settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Shape,
    Grain,
    Metallic,
    Roughness,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Shape => "shape",
            Role::Grain => "grain",
            Role::Metallic => "metallic",
            Role::Roughness => "roughness",
        }
    }
}

/// Something in a brush's files that was left out of the brush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// An image the file holds but that couldn't be taken (past the limits, or damaged).
    Image(Role, Failure),
    /// The dual brush's own files (`Sub01`) wouldn't read: the brush goes without a second.
    Second(Failure),
}

/// The most an archive of settings is read at (they take a few tens of kilobytes).
const MOST_ARCHIVE: usize = 16 << 20;

/// The most an image (or a preview, or a picture) of a brush is read at, packed: past it, a file is
/// as good as damaged (a brush's images are a few megabytes at the most).
const MOST_IMAGE: usize = 48 << 20;

/// The most a set's list is read at.
const MOST_LIST: usize = 4 << 20;

/// The most an outside brush engine's data is read at.
const MOST_ENGINE_DATA: usize = 64 << 20;

/// The longest name a folder of a set may have.
const MOST_FOLDER_NAME: usize = 255;

/// What a file's entry gave when asked for within a limit.
enum Fetched {
    Absent,
    Got(Vec<u8>),
    Refused(Failure),
}

/// Entry `name` of `zip` if it is there and no larger than `most`.
fn fetch(zip: &ZipReader<'_>, name: &str, most: usize) -> Fetched {
    match zip.size(name) {
        None => Fetched::Absent,
        Some(size) if size > most => Fetched::Refused(Failure::TooLarge),
        Some(_) => zip.read(name).map_or(Fetched::Refused(Failure::Damaged), Fetched::Got),
    }
}

/// Entry `name` of `zip` within `most` bytes, none if it is absent or refused.
fn get(zip: &ZipReader<'_>, name: &str, most: usize) -> Option<Vec<u8>> {
    match fetch(zip, name, most) {
        Fetched::Got(bytes) => Some(bytes),
        _ => None,
    }
}

/// A shape or grain image as a brush file names it.
#[derive(Clone, Debug, PartialEq)]
pub enum Texture {
    /// No image: the round tip, or no grain.
    None,
    /// An image that comes with the app that made the file, by its file name (not in the file).
    Stock { name: String, inverted: bool },
    /// An image in the file (PNG or JPEG bytes).
    Image { bytes: Vec<u8>, inverted: bool },
}

/// Canvas pixels a stamp's square is across at the most size, for each 1 of the file's `maxSize`.
pub const PIXELS_PER_SIZE: f32 = 256.0;

/// How much of a stamp's square a hard round tip drawn as an image covers: a round tip of ours
/// (which fills its stamp) stands in for one at this share of the size.
pub const ROUND_TIP_SHARE: f32 = 0.8157;

/// Sets `brush`'s sizes from a file's (`maxSize`, `minSize`, in units of its
/// [`Brush::size_unit`], so its shape first), the least kept no larger than the most, and the most
/// no larger than its size controls reach (its spacing sets that, so its spacing first): kept as
/// the controls' places, a size past their end would come back smaller after a restart.
pub fn set_sizes(brush: &mut Brush, max_size: f32, min_size: Option<f32>) {
    let unit = brush.size_unit();
    if max_size.is_finite() {
        brush.max_size = (max_size.max(0.0) * unit).max(0.5).min(brush.most_size() * unit);
    }
    if let Some(min) = min_size.filter(|m| m.is_finite()) {
        brush.min_size = (min.max(0.0) * unit).min(brush.max_size);
    }
}

/// How a control's value is kept in the file.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kept {
    /// As it is.
    Same,
    /// As it is, as a whole number.
    Whole,
    /// The control to the power 2.2, times this (spacing and jitter).
    Curve(f32),
    /// Times this.
    Times(f32),
    /// The control squared, times 16 (grain scale).
    Squared16,
    /// 1 less the control.
    Complement,
    /// A switch.
    Switch,
    /// A choice of three whose last two the file keeps the other way round (the hover fill:
    /// none, shape, all in the list; none, all, shape in the file).
    LastTwoSwapped,
}

/// The list's place for the file's number, or the other way (the same swap both ways).
fn swap_last_two(v: f64) -> f64 {
    match v.round() as i64 {
        1 => 2.0,
        2 => 1.0,
        _ => v,
    }
}

/// The file's number for control value `c`.
fn to_file(kept: Kept, c: f32) -> Value {
    let c = f64::from(c);
    match kept {
        Kept::Same => Value::Real(c),
        Kept::Whole => Value::Int(c.round() as i64),
        Kept::Curve(scale) => Value::Real(f64::from(scale) * c.max(0.0).powf(2.2)),
        Kept::Times(k) => Value::Real(c * f64::from(k)),
        Kept::Squared16 => Value::Real(16.0 * c * c),
        Kept::Complement => Value::Real(1.0 - c),
        Kept::Switch => Value::Bool(c >= 0.5),
        Kept::LastTwoSwapped => Value::Int(swap_last_two(c) as i64),
    }
}

/// The control value for the file's number `v`.
fn to_control(kept: Kept, v: f64) -> f32 {
    let c = match kept {
        Kept::Same | Kept::Whole | Kept::Switch => v,
        Kept::Curve(scale) => (v / f64::from(scale)).max(0.0).powf(1.0 / 2.2),
        Kept::Times(k) => v / f64::from(k),
        Kept::Squared16 => (v / 16.0).max(0.0).sqrt(),
        Kept::Complement => 1.0 - v,
        Kept::LastTwoSwapped => swap_last_two(v),
    };
    c as f32
}

/// A setting of a brush file that is past what the control for it holds: the control holds the
/// range's end, so the brush draws with that.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// The file's key for the setting.
    pub key: &'static str,
    /// The number the file holds, and the number it is held at (the range's end), both as the file
    /// has them.
    pub file: f64,
    pub held: f64,
}

/// The least and the most the control holds (what a value is kept to), found by giving it numbers
/// far past either end; none for one that takes any number (an angle, which turns round) or has
/// just the one value.
pub fn control_range(control: &str) -> Option<(f32, f32)> {
    let ask = |v: f32| {
        let mut brush = Brush::round_pen();
        brush.set_setting(control, v);
        brush.setting(control)
    };
    let (least, most) = (ask(-1.0e9), ask(1.0e9));
    (least.is_finite() && most.is_finite() && most - least > 1.0e-6).then_some((least, most))
}

/// Whether the file's number `value` for the control `control` is past what the control holds (a
/// setting that is a size of something: the choices, and the switches, have no such end), and if
/// so, what it is held at. Told of, so that a brush that draws less than its file asks for says so.
pub fn held_at_the_end(control: &str, value: f32) -> Option<Held> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static RANGES: OnceLock<HashMap<&'static str, Option<(f32, f32)>>> = OnceLock::new();
    let ranges = RANGES.get_or_init(|| {
        PLAIN
            .iter()
            .filter(|(_, _, kept)| !matches!(kept, Kept::Whole | Kept::Switch | Kept::LastTwoSwapped))
            .map(|&(control, _, _)| (control, control_range(control)))
            .collect()
    });
    let &(_, key, kept) = PLAIN.iter().find(|(c, _, _)| *c == control)?;
    let (least, most) = (*ranges.get(control)?)?;
    let slack = 1.0e-4 * most.abs().max(least.abs()).max(1.0);
    let end = if value > most + slack {
        most
    } else if value < least - slack {
        least
    } else {
        return None;
    };
    let number = |v: Value| match v {
        Value::Real(r) => r,
        Value::Int(i) => i as f64,
        _ => f64::from(end),
    };
    Some(Held { key, file: number(to_file(kept, value)), held: number(to_file(kept, end)) })
}

impl Kept {
    /// How the file holds a control's value, in words.
    fn describe(self) -> String {
        match self {
            Kept::Same => "as it is".to_owned(),
            Kept::Whole => "as a whole number".to_owned(),
            Kept::Curve(k) => format!("{k} \u{d7} control^2.2"),
            Kept::Times(k) => format!("control \u{d7} {k}"),
            Kept::Squared16 => "16 \u{d7} control\u{b2}".to_owned(),
            Kept::Complement => "1 \u{2212} control".to_owned(),
            Kept::Switch => "on or off".to_owned(),
            Kept::LastTwoSwapped => "a choice of three, the last two the other way round".to_owned(),
        }
    }
}

/// One of the settings that files keep one to one with a control here (see the compatibility
/// document, which lists each).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlainSetting {
    /// The control's name here.
    pub control: &'static str,
    /// The file's key for it.
    pub key: &'static str,
    /// How the file holds the control's value, in words.
    pub kept: String,
    /// Whether the control is a choice or a switch (it has no end to go past).
    pub choice: bool,
}

/// Every setting the files keep one to one with a control, in the order they are read.
pub fn plain_settings() -> Vec<PlainSetting> {
    PLAIN
        .iter()
        .map(|&(control, key, kept)| PlainSetting {
            control,
            key,
            kept: kept.describe(),
            choice: matches!(kept, Kept::Whole | Kept::Switch | Kept::LastTwoSwapped),
        })
        .collect()
}

/// The controls kept one to one: the studio's key, the file's, and how.
const PLAIN: &[(&str, &str, Kept)] = &[
    // stroke path and stabilization
    ("spacing", "plotSpacing", Kept::Curve(2.0)),
    ("spacing_jitter", "plotSpacingJitter", Kept::Times(10.0)),
    ("spacing_version", "plotSpacingVersion", Kept::Whole),
    ("jitter_lateral", "plotJitter", Kept::Curve(3.0)),
    ("jitter_linear", "plotJitterLongitudinal", Kept::Curve(3.0)),
    ("falloff", "dynamicsFalloff", Kept::Same),
    ("streamline", "plotSmoothing", Kept::Same),
    ("streamline_pressure", "dynamicsPressureSmoothing", Kept::Same),
    ("stabilization", "plotMovingAverageStabilization", Kept::Same),
    ("motion_filtering", "plotFFTSmoothingAmount", Kept::Same),
    ("motion_expression", "plotFFTSmoothingBias", Kept::Same),
    // taper: the pen's, then touch's
    ("pen_taper_start", "pencilTaperStartLength", Kept::Same),
    ("pen_taper_end", "pencilTaperEndLength", Kept::Same),
    ("pen_taper_size", "pencilTaperSize", Kept::Same),
    ("pen_taper_opacity", "pencilTaperOpacity", Kept::Same),
    ("pen_taper_pressure", "taperPressure", Kept::Same),
    ("pen_taper_tip", "pencilTaperShape", Kept::Same),
    ("pen_taper_link", "pencilTaperSizeLinked", Kept::Switch),
    ("pen_tip_animation", "pencilTipAnimation", Kept::Switch),
    ("touch_taper_start", "taperStartLength", Kept::Same),
    ("touch_taper_end", "taperEndLength", Kept::Same),
    ("touch_taper_size", "taperSize", Kept::Same),
    ("touch_taper_opacity", "taperOpacity", Kept::Same),
    ("touch_taper_tip", "taperShape", Kept::Same),
    ("touch_taper_link", "taperSizeLinked", Kept::Switch),
    // shape
    ("relative_to_stroke", "shapeRollMode", Kept::Whole),
    ("shape_rotation", "shapeRotation", Kept::Same),
    ("scatter", "shapeScatter", Kept::Times(2.0)),
    ("count_jitter", "shapeCountJitter", Kept::Same),
    ("randomized", "shapeRandomise", Kept::Switch),
    ("flip_x", "shapeFlipXJitter", Kept::Switch),
    ("flip_y", "shapeFlipYJitter", Kept::Switch),
    ("roundness", "shapeRoundness", Kept::Same),
    ("pressure_roundness", "dynamicsPressureShapeRoundnessMinimum", Kept::Complement),
    ("tilt_roundness", "dynamicsTiltShapeRoundnessMinimum", Kept::Complement),
    ("roundness_jitter_y", "jitterShapeRoundness", Kept::Same),
    ("roundness_jitter_x", "jitterShapeRoundnessX", Kept::Same),
    // grain
    ("grain_behavior", "textureApplication", Kept::Whole),
    ("grain_movement", "textureMovement", Kept::Same),
    ("grain_scale", "textureScale", Kept::Squared16),
    ("grain_zoom", "textureZoom", Kept::Same),
    ("grain_rotation", "textureRotation", Kept::Same),
    ("grain_depth", "grainDepth", Kept::Same),
    ("grain_depth_min", "grainDepthMinimum", Kept::Same),
    ("grain_depth_jitter", "grainDepthJitter", Kept::Same),
    ("grain_offset_jitter", "textureOffsetJitter", Kept::Switch),
    ("grain_brightness", "textureBrightness", Kept::Same),
    ("grain_contrast", "textureContrast", Kept::Same),
    ("grain_follows_camera", "texturizedGrainFollowsCamera", Kept::Switch),
    // rendering
    ("flow", "dynamicsGlazedFlow", Kept::Same),
    ("wet_edges", "wetEdgesAmount", Kept::Same),
    ("burnt_edges", "burntEdgesAmount", Kept::Same),
    ("luminance_blending", "blendGammaCorrect", Kept::Switch),
    ("alpha_threshold", "alphaThreshold", Kept::Switch),
    ("alpha_threshold_amount", "alphaThresholdAmount", Kept::Same),
    ("classic_combine", "legacyNormalDual", Kept::Switch),
    // wet mix
    ("wet_dilution", "dynamicsMix", Kept::Same),
    ("wet_charge", "dynamicsLoad", Kept::Same),
    ("wet_attack", "dynamicsPressureMix", Kept::Same),
    ("wet_pull", "dynamicsWetAccumulation", Kept::Same),
    ("wet_grade", "dynamicsMixSoftening", Kept::Same),
    ("wet_blur", "dynamicsBlur", Kept::Same),
    ("wet_blur_jitter", "dynamicsBlurJitter", Kept::Same),
    ("wet_jitter", "dynamicsWetnessJitter", Kept::Same),
    // colour dynamics
    ("stamp_hue", "dynamicsJitterHue", Kept::Same),
    ("stamp_saturation", "dynamicsJitterSaturation", Kept::Same),
    ("stamp_lightness", "dynamicsJitterLightness", Kept::Same),
    ("stamp_darkness", "dynamicsJitterDarkness", Kept::Same),
    ("stamp_secondary", "jitterSecondary", Kept::Same),
    ("stroke_hue", "dynamicsJitterStrokeHue", Kept::Same),
    ("stroke_saturation", "dynamicsJitterStrokeSaturation", Kept::Same),
    ("stroke_lightness", "dynamicsJitterStrokeLightness", Kept::Same),
    ("stroke_darkness", "dynamicsJitterStrokeDarkness", Kept::Same),
    ("stroke_secondary", "jitterStrokeSecondary", Kept::Same),
    ("pressure_hue", "dynamicsPressureHue", Kept::Same),
    ("pressure_saturation", "dynamicsPressureSaturation", Kept::Same),
    ("pressure_brightness", "dynamicsPressureBrightness", Kept::Same),
    ("pressure_secondary", "dynamicsPressureSecondaryColor", Kept::Same),
    ("tilt_hue", "dynamicsTiltHue", Kept::Same),
    ("tilt_saturation", "dynamicsTiltSaturation", Kept::Same),
    ("tilt_brightness", "dynamicsTiltBrightness", Kept::Same),
    ("tilt_secondary", "dynamicsTiltSecondaryColor", Kept::Same),
    ("roll_hue", "dynamicsRollHue", Kept::Same),
    ("roll_saturation", "dynamicsRollSaturation", Kept::Same),
    ("roll_brightness", "dynamicsRollBrightness", Kept::Same),
    ("roll_secondary", "dynamicsRollSecondaryColor", Kept::Same),
    // dynamics
    ("speed_size", "dynamicsSpeedSize", Kept::Same),
    ("speed_opacity", "dynamicsSpeedOpacity", Kept::Same),
    ("speed_spacing", "plotSpacingSpeed", Kept::Times(10.0)),
    ("jitter_size", "dynamicsJitterSize", Kept::Same),
    ("jitter_opacity", "dynamicsJitterOpacity", Kept::Same),
    // the pen
    ("pressure_size", "dynamicsPressureSize", Kept::Same),
    ("pressure_opacity", "dynamicsPressureOpacity", Kept::Same),
    ("pressure_flow", "dynamicsPressureOpacityTransfer", Kept::Same),
    ("pressure_bleed", "dynamicsPressureBleed", Kept::Curve(1.0)),
    ("tilt_angle", "dynamicsTiltAngle", Kept::Same),
    ("opacity_tilt_angle", "opacityTiltAngle", Kept::Same),
    ("size_tilt_angle", "sizeTiltAngle", Kept::Same),
    ("gradation_tilt_angle", "gradationTiltAngle", Kept::Same),
    ("bleed_tilt_angle", "bleedTiltAngle", Kept::Same),
    ("roundness_tilt_angle", "shapeRoundnessTiltAngle", Kept::Same),
    ("hue_tilt_angle", "hueTiltAngle", Kept::Same),
    ("saturation_tilt_angle", "saturationTiltAngle", Kept::Same),
    ("brightness_tilt_angle", "brightnessTiltAngle", Kept::Same),
    ("secondary_tilt_angle", "secondaryColorTiltAngle", Kept::Same),
    // tilt switches: leaning drives the jitter, count or depth (each from its own angle)
    ("jitter_lateral_tilt", "plotJitterTilt", Kept::Switch),
    ("jitter_lateral_tilt_angle", "plotJitterTiltAngle", Kept::Same),
    ("jitter_linear_tilt", "plotJitterLongitudinalTilt", Kept::Switch),
    ("jitter_linear_tilt_angle", "plotJitterLongitudinalTiltAngle", Kept::Same),
    ("count_tilt", "shapeCountTilt", Kept::Switch),
    ("count_tilt_angle", "shapeCountTiltAngle", Kept::Same),
    ("grain_depth_tilt", "textureDepthTilt", Kept::Switch),
    ("grain_depth_tilt_angle", "textureDepthTiltAngle", Kept::Same),
    ("stamp_hue_tilt", "hueJitterTilt", Kept::Switch),
    ("stamp_hue_tilt_angle", "hueJitterTiltAngle", Kept::Same),
    ("stamp_saturation_tilt", "saturationJitterTilt", Kept::Switch),
    ("stamp_saturation_tilt_angle", "saturationJitterTiltAngle", Kept::Same),
    ("stamp_lightness_tilt", "lightnessJitterTilt", Kept::Switch),
    ("stamp_lightness_tilt_angle", "lightnessJitterTiltAngle", Kept::Same),
    ("stamp_darkness_tilt", "darknessJitterTilt", Kept::Switch),
    ("stamp_darkness_tilt_angle", "darknessJitterTiltAngle", Kept::Same),
    ("stamp_secondary_tilt", "secondaryColorJitterTilt", Kept::Switch),
    ("stamp_secondary_tilt_angle", "secondaryColorJitterTiltAngle", Kept::Same),
    ("attack_tilt", "attackTilt", Kept::Switch),
    ("attack_tilt_angle", "attackTiltAngle", Kept::Same),
    // the barrel roll's switch for the attack, as `attackTilt` is the tilt's
    ("attack_roll", "attackRoll", Kept::Switch),
    ("tilt_roundness_max", "dynamicsTiltShapeRoundness", Kept::Same),
    // the roundness at full pressure (the tilt's counterpart above), and a switch on the
    // pressure's size: kept for a brush shared again, not drawn
    ("pressure_roundness_max", "dynamicsPressureShapeRoundness", Kept::Same),
    ("pressure_size_clamped", "maxPressureSizeClamped", Kept::Switch),
    ("tilt_opacity", "dynamicsTiltOpacity", Kept::Same),
    ("tilt_gradation", "dynamicsTiltGradation", Kept::Same),
    ("tilt_bleed", "dynamicsTiltBleed", Kept::Curve(1.0)),
    ("tilt_size", "dynamicsTiltSize", Kept::Same),
    ("tilt_size_compression", "dynamicsTiltCompression", Kept::Same),
    ("roll_size", "dynamicsRollSize", Kept::Same),
    ("roll_opacity", "dynamicsRollOpacity", Kept::Same),
    ("roll_bleed", "dynamicsRollBleed", Kept::Same),
    ("cursor_outline", "hoverOutline", Kept::Whole),
    ("hover_pressure", "hoverPressure", Kept::Same),
    ("hover_fill", "hoverFill", Kept::LastTwoSwapped),
    // properties and preview
    ("orient_to_screen", "oriented", Kept::Switch),
    ("smudge_pull", "dynamicsSmudgeAccumulation", Kept::Same),
    ("max_opacity", "maxOpacity", Kept::Same),
    ("min_opacity", "minOpacity", Kept::Same),
    ("preview_stamp", "stamp", Kept::Switch),
    ("preview_size", "previewSize", Kept::Same),
    ("preview_pressure_min", "previewPressureMinimum", Kept::Same),
    ("preview_pressure_scale", "previewPressureScale", Kept::Times(2.0)),
    ("preview_wet_mix", "previewWetMixEnabled", Kept::Switch),
    ("preview_tilt", "previewTiltEnabled", Kept::Switch),
    // the materials it paints on a model: metalness, roughness and height, each source tiled as
    // the grain is
    ("metallic_amount", "metallicAmount", Kept::Same),
    ("metallic_scale", "metallicScale", Kept::Squared16),
    ("roughness_amount", "roughnessAmount", Kept::Same),
    ("roughness_scale", "roughnessScale", Kept::Squared16),
    ("height_amount", "heightAmount", Kept::Same),
    ("height_scale", "heightScale", Kept::Squared16),
    ("pressure_size_response", "dynamicsPressureSizeSpeed", Kept::Same),
    ("pressure_opacity_response", "dynamicsPressureOpacitySpeed", Kept::Same),
    ("pressure_bleed_response", "dynamicsPressureBleedSpeed", Kept::Same),
    ("pressure_roundness_response", "dynamicsPressureResponse", Kept::Same),
    ("preview_tilt_offset", "previewTiltAngleOffset", Kept::Same),
];

/// Rendering modes as the studio lists them, by the file's three switches (recursive mixing, the
/// most transfer, modulated transfer).
const RENDERING: [(bool, bool, bool); 6] = [
    (false, true, false),
    (false, true, true),
    (false, false, false),
    (false, false, true),
    (true, false, true),
    (true, false, false),
];

/// Behind as brush files number their blend modes (between Soft Light and Shade).
const BEHIND_NUMBER: i64 = 18;

/// Darken as files number it, and as older files did (where Shade is now); Add, which a dual
/// brush's two strokes once combined by.
const DARKEN: i64 = 34;
const OLD_DARKEN: i64 = 19;
const OLD_ADD: i64 = 3;

/// What a file means by the keys it may not have that aren't 0 then (a file from before the
/// control was kept draws as such a brush did): the shape whole, the grain at full depth and
/// offset each stroke, the tip shown live, the roundness unchanged by pressure and tilt, a lean's
/// growth across the stroke only, the tilt angle a tenth of a turn's quarter, the flow full, the
/// smudge pulling half, the preview's size and pressure, the hover, the materials' amounts and
/// scales. Any other key a file doesn't have is 0.
const ABSENT: &[(&str, f64)] = &[
    ("shapeRoundness", 1.0),
    ("grainDepth", 1.0),
    ("textureOffsetJitter", 1.0),
    ("texturizedGrainFollowsCamera", 1.0),
    ("pencilTipAnimation", 1.0),
    ("dynamicsPressureShapeRoundness", 1.0),
    ("dynamicsPressureShapeRoundnessMinimum", 1.0),
    ("dynamicsTiltShapeRoundness", 1.0),
    ("dynamicsTiltShapeRoundnessMinimum", 1.0),
    ("dynamicsTiltCompression", 1.0),
    ("dynamicsTiltAngle", 0.1),
    ("dynamicsGlazedFlow", 1.0),
    ("dynamicsSmudgeAccumulation", 0.5),
    ("previewSize", 0.3),
    ("previewPressureScale", 1.0),
    ("hoverPressure", 0.1),
    ("hoverFill", 1.0),
    ("hoverOutline", 1.0),
    ("metallicScale", 0.16),
    ("roughnessAmount", 0.5),
    ("roughnessScale", 0.16),
    ("heightAmount", 0.5),
    ("heightScale", 0.16),
];

/// The value a file without `key` has for it; none for a key whose control then follows another
/// (each tilt control's own angle the tilt angle's, the linear jitter's tilt the lateral's) and
/// for the most opacity (a brush that paints nothing helps no one).
fn absent(f: &Fields<'_>, key: &str) -> Option<f64> {
    match key {
        k if k.ends_with("TiltAngle") && k != "dynamicsTiltAngle" => None,
        "plotJitterLongitudinalTilt" | "maxOpacity" => None,
        // the wet mix's pull, as far as the smudge's
        "dynamicsWetAccumulation" => Some(f.num("dynamicsSmudgeAccumulation").unwrap_or(0.5)),
        _ => Some(ABSENT.iter().find(|(k, _)| *k == key).map_or(0.0, |&(_, v)| v)),
    }
}

/// The number of stamps a place for the count a file stores: one more than fifteen times it,
/// whole (so a sixteenth for each stamp, as files are written, reads back the same).
fn stamp_count(stored: f64) -> f32 {
    ((stored * 15.0).floor() + 1.0).clamp(1.0, 16.0) as f32
}

/// A brush file's root object's values, read through; the keys asked for are kept, so that what
/// the file holds beyond them can be told of.
struct Fields<'a> {
    root: Object<'a>,
    asked: std::cell::RefCell<std::collections::HashSet<String>>,
}

impl Fields<'_> {
    fn ask(&self, key: &str) {
        if let Ok(mut asked) = self.asked.try_borrow_mut()
            && !asked.contains(key)
        {
            asked.insert(key.to_owned());
        }
    }
    fn num(&self, key: &str) -> Option<f64> {
        self.ask(key);
        self.root.real(key).or_else(|| self.root.bool(key).map(|b| if b { 1.0 } else { 0.0 }))
    }
    /// The first of `keys` the file has (all of them counted as asked for: the later ones are for
    /// files from before the earlier).
    fn first(&self, keys: &[&str]) -> Option<f64> {
        keys.iter().for_each(|k| self.ask(k));
        keys.iter().find_map(|k| self.num(k))
    }
    fn flag(&self, key: &str) -> bool {
        self.num(key).is_some_and(|v| v >= 0.5)
    }
    /// A string, none for the archive's null.
    fn text(&self, key: &str) -> Option<String> {
        self.ask(key);
        self.root.string(key).filter(|s| s != "$null" && !s.is_empty())
    }
    /// A curve's points ("{x, y}" strings).
    fn curve(&self, key: &str) -> Option<Vec<Vec2>> {
        self.ask(key);
        let points: Vec<Vec2> = self
            .root
            .object(key)?
            .values("points")
            .iter()
            .filter_map(|v| {
                let s = v.as_str()?;
                let (x, y) = s.trim_matches(|c| c == '{' || c == '}').split_once(',')?;
                Some(Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
            })
            .collect();
        (points.len() >= 2).then_some(points)
    }
    fn reals(&self, key: &str) -> Vec<f32> {
        self.ask(key);
        self.root.values(key).iter().filter_map(|v| v.as_real()).map(|v| v as f32).collect()
    }
    /// The fields of the file this reader never asked for (not the archive's own `$class`), by name.
    fn unread(&self) -> Vec<String> {
        let asked = self.asked.try_borrow().map(|a| a.clone()).unwrap_or_default();
        let mut keys: Vec<String> = self
            .root
            .keys()
            .into_iter()
            .filter(|k| !k.starts_with('$') && !asked.contains(*k))
            .map(str::to_owned)
            .collect();
        keys.sort_unstable();
        keys
    }
}

/// Reads a brush file; none if it isn't one.
pub fn read(bytes: &[u8]) -> Option<BrushFile> {
    read_in(&ZipReader::new(bytes)?, "").ok()
}

/// Reads a set file: the set's name and its brushes in order, those that read (see [`SetFile`] to
/// know of those that don't); none if it isn't one, or none of its brushes read.
pub fn read_set(bytes: &[u8]) -> Option<(String, Vec<BrushFile>)> {
    let set = SetFile::open(bytes)?;
    let brushes: Vec<BrushFile> = set.folders.iter().filter_map(|f| set.read(f).ok()).collect();
    (!brushes.is_empty()).then_some((set.name, brushes))
}

/// A set file opened: its list read, its brushes not yet, so that each can be read, made and let
/// go of in turn (a set may hold hundreds, each with images of its own).
pub struct SetFile<'a> {
    zip: ZipReader<'a>,
    pub name: String,
    /// The folders the set's list names, in its order, each once: the brushes it holds. (A folder
    /// of the file that the list doesn't name is no brush of the set: the copies a brush keeps to
    /// reset to, and its dual brush, sit inside its own folder.)
    pub folders: Vec<String>,
    /// Folders the list names more than once (each is read once, at its first place).
    pub repeated: Vec<String>,
    /// Folders of the file that hold a brush its list doesn't name (not brought in).
    pub unlisted: Vec<String>,
    /// Entries of the file whose name an earlier one has, holding something else than it (the first
    /// is the one read). Repeated names with the same contents, as Procreate writes its empty
    /// `.empty` markers, are not counted.
    pub repeated_entries: usize,
}

impl<'a> SetFile<'a> {
    /// The set in `bytes`; none if it isn't one (no list, or not one that reads).
    pub fn open(bytes: &'a [u8]) -> Option<SetFile<'a>> {
        let zip = ZipReader::new(bytes)?;
        let Fetched::Got(list) = fetch(&zip, "brushset.plist", MOST_LIST) else { return None };
        let (name, listed) = set_list(&list)?;
        let mut folders: Vec<String> = Vec::with_capacity(listed.len());
        let mut repeated = Vec::new();
        for folder in listed {
            if folders.contains(&folder) {
                if !repeated.contains(&folder) {
                    repeated.push(folder);
                }
            } else {
                folders.push(folder);
            }
        }
        // brushes in the file's top folders that the list leaves out
        let unlisted: Vec<String> = zip
            .names()
            .filter_map(|n| n.strip_suffix("/Brush.archive"))
            .filter(|f| !f.contains('/') && !folders.iter().any(|l| l == f))
            .map(str::to_owned)
            .collect();
        let repeated_entries = zip.repeated_entries();
        Some(SetFile { zip, name, folders, repeated, unlisted, repeated_entries })
    }

    /// The brush in `folder` (one of [`SetFile::folders`]).
    pub fn read(&self, folder: &str) -> Result<BrushFile, Failure> {
        if !safe_folder(folder) {
            return Err(Failure::Name);
        }
        read_in(&self.zip, &format!("{folder}/"))
    }
}

/// Whether `folder` is a name a folder of a file may have: not empty, not long, no way up out of
/// the file, no path from the root, no control characters.
fn safe_folder(folder: &str) -> bool {
    !folder.trim().is_empty()
        && folder.len() <= MOST_FOLDER_NAME
        && !folder.starts_with('/')
        && !folder.contains('\\')
        && !folder.chars().any(char::is_control)
        && folder.split('/').all(|part| part != ".." && part != ".")
}

/// The set's name and its brushes' folders from `brushset.plist` (XML or binary).
fn set_list(bytes: &[u8]) -> Option<(String, Vec<String>)> {
    if bytes.starts_with(b"bplist") {
        let root = crate::plist::read(bytes)?;
        let Value::Dict(fields) = root else { return None };
        let get = |k: &str| fields.iter().find(|(key, _)| key == k).map(|(_, v)| v);
        let name = get("name").and_then(|v| v.as_str()).unwrap_or("Imported").to_owned();
        let folders = get("brushes")?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
        return Some((name, folders));
    }
    let text = std::str::from_utf8(bytes).ok()?;
    // the string after `<key>name</key>`, and the strings in the array after `<key>brushes</key>`
    let after = |key: &str| text.split_once(&format!("<key>{key}</key>")).map(|(_, rest)| rest);
    let strings = |part: &str| -> Vec<String> {
        part.split("<string>").skip(1).filter_map(|s| s.split_once("</string>").map(|(v, _)| unescape(v))).collect()
    };
    let name = after("name").and_then(|rest| strings(rest).into_iter().next()).unwrap_or_else(|| "Imported".to_owned());
    let array = after("brushes")?.split_once("</array>")?.0;
    Some((name, strings(array)))
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Where brush files keep each [`PressureCurve`].
pub const PRESSURE_CURVES: [(PressureCurve, &str); 36] = [
    (PressureCurve::LateralJitter, "dynamicsPressurePlotJitterCurve"),
    (PressureCurve::LinearJitter, "dynamicsPressurePlotJitterLongitudinalCurve"),
    (PressureCurve::Count, "dynamicsPressureStampCountCurve"),
    (PressureCurve::CountJitter, "dynamicsPressureStampCountJitterCurve"),
    (PressureCurve::SizeJitter, "dynamicsPressureSizeJitterCurve"),
    (PressureCurve::OpacityJitter, "dynamicsPressureOpacityJitterCurve"),
    (PressureCurve::Scatter, "dynamicsPressureShapeScatterCurve"),
    (PressureCurve::RoundnessJitterY, "dynamicsPressureShapeRoundessVerticalJitterCurve"),
    (PressureCurve::RoundnessJitterX, "dynamicsPressureShapeRoundessHorizontalJitterCurve"),
    (PressureCurve::GrainMovement, "dynamicsPressureGrainMovementCurve"),
    (PressureCurve::GrainScale, "dynamicsPressureGrainScaleCurve"),
    (PressureCurve::GrainZoom, "dynamicsPressureGrainZoomCurve"),
    (PressureCurve::GrainDepth, "dynamicsPressureGrainDepthCurve"),
    (PressureCurve::GrainDepthJitter, "dynamicsPressureGrainDepthJitterCurve"),
    (PressureCurve::WetGrade, "dynamicsPressureGradeCurve"),
    (PressureCurve::WetBlur, "dynamicsPressureBlurCurve"),
    (PressureCurve::WetBlurJitter, "dynamicsPressureBlurJitterCurve"),
    (PressureCurve::WetnessJitter, "dynamicsPressureWetnessCurve"),
    (PressureCurve::Hue, "dynamicsPressureHueCurve"),
    (PressureCurve::Saturation, "dynamicsPressureSaturationCurve"),
    (PressureCurve::Brightness, "dynamicsPressureBrightnessCurve"),
    (PressureCurve::Secondary, "dynamicsPressureSecondaryColorCurve"),
    (PressureCurve::HueJitter, "dynamicsPressureHueJitterCurve"),
    (PressureCurve::SaturationJitter, "dynamicsPressureSaturationJitterCurve"),
    (PressureCurve::LightnessJitter, "dynamicsPressureLightnessJitterCurve"),
    (PressureCurve::DarknessJitter, "dynamicsPressureDarknessJitterCurve"),
    (PressureCurve::SecondaryJitter, "dynamicsPressureSecondaryColorJitterCurve"),
    (PressureCurve::Flow, "dynamicsPressureTransferModulationCurve"),
    (PressureCurve::Bleed, "dynamicsPressureBleedCurve"),
    (PressureCurve::Roundness, "dynamicsPressureShapeRoundnessCurve"),
    (PressureCurve::Dilution, "dynamicsPressureDilutionCurve"),
    (PressureCurve::Charge, "dynamicsPressureCharge"),
    (PressureCurve::Attack, "dynamicsPressureAttackCurve"),
    (PressureCurve::WetPull, "dynamicsPressureWetPullCurve"),
    (PressureCurve::SmudgePull, "dynamicsPressureSmudgePullCurve"),
    (PressureCurve::SpacingJitter, "dynamicsPressurePlotSpacingJitter"),
];

/// The key brush files keep `kind` under.
pub fn pressure_curve_key(kind: PressureCurve) -> &'static str {
    PRESSURE_CURVES.iter().find(|(k, _)| *k == kind).map_or("", |(_, key)| key)
}

/// The curve kept under `key`, if it is one.
pub fn pressure_curve_of(key: &str) -> Option<PressureCurve> {
    PRESSURE_CURVES.iter().find(|(_, k)| *k == key).map(|(kind, _)| *kind)
}

/// Reads the brush whose files are under `prefix` in `zip`.
fn read_in(zip: &ZipReader<'_>, prefix: &str) -> Result<BrushFile, Failure> {
    let bytes = match fetch(zip, &format!("{prefix}Brush.archive"), MOST_ARCHIVE) {
        Fetched::Absent => return Err(Failure::Missing),
        Fetched::Refused(why) => return Err(why),
        Fetched::Got(bytes) => bytes,
    };
    let archive = Archive::read(&bytes).ok_or(Failure::NotABrush)?;
    let root = archive.root().ok_or(Failure::NotABrush)?;
    let f = Fields { root, asked: Default::default() };
    // (about the file, not about how the brush draws: its version is told by what it holds, as an
    // older file's missing keys say what such a brush had)
    for key in ["version", "creationDate", "color", "importedFromABR", "previewRenderDisabled"] {
        f.ask(key);
    }
    let mut problems: Vec<Problem> = Vec::new();
    let mut settings: Vec<(String, f32)> = Vec::new();
    // (a control set again takes the later value, where it was first set)
    let mut set = |key: &str, v: f32| {
        if v.is_finite() {
            match settings.iter_mut().find(|(k, _)| k == key) {
                Some(kept) => kept.1 = v,
                None => settings.push((key.to_owned(), v)),
            }
        }
    };
    for &(control, key, kept) in PLAIN {
        if let Some(v) = f.num(key).or_else(|| absent(&f, key)) {
            set(control, to_control(kept, v));
        }
    }
    // a file from before each use of the pressure followed it at its own speed has one for all
    if let Some(v) = f.num("dynamicsPressureSpeed") {
        for control in [
            "pressure_size_response",
            "pressure_opacity_response",
            "pressure_bleed_response",
            "pressure_roundness_response",
        ] {
            set(control, v as f32);
        }
    }
    // a file without the pen's own taper keys tapers a pen as it does touch
    for (pen, touch, control) in [
        ("pencilTaperStartLength", "taperStartLength", "pen_taper_start"),
        ("pencilTaperEndLength", "taperEndLength", "pen_taper_end"),
        ("pencilTaperSize", "taperSize", "pen_taper_size"),
        ("pencilTaperOpacity", "taperOpacity", "pen_taper_opacity"),
        ("pencilTaperShape", "taperShape", "pen_taper_tip"),
    ] {
        if f.num(pen).is_none()
            && let Some(v) = f.num(touch)
        {
            set(control, v as f32);
        }
    }
    // a file from before the linear jitter had its own keys jitters along the stroke as it does
    // across (its tilt switch and angle then follow the lateral's, see `Brush::setting`); one with
    // its own but no tilt keys has the switch off and the angle the tilt angle
    if f.num("plotJitterLongitudinal").is_none() {
        if let Some(v) = f.num("plotJitter") {
            set("jitter_linear", to_control(Kept::Curve(3.0), v));
        }
    } else {
        if f.num("plotJitterLongitudinalTilt").is_none() {
            set("jitter_linear_tilt", 0.0);
        }
        if f.num("plotJitterLongitudinalTiltAngle").is_none()
            && let Some(v) = f.num("dynamicsTiltAngle")
        {
            set("jitter_linear_tilt_angle", v as f32);
        }
    }
    if let Some(v) = f.num("shapeCount") {
        let count = stamp_count(v);
        set("count", (count - 1.0) / (crate::studio::MAX_COUNT as f32 - 1.0));
    }
    // (both are asked for, whichever the first says, or the second would be told of as unread)
    let (rolls, leans) = (f.flag("shapeRoll"), f.flag("shapeAzimuth"));
    let style = if rolls {
        2.0
    } else if leans {
        1.0
    } else {
        0.0
    };
    set("input_style", style);
    // older files without a spacing version: the older spacing if they have a dual brush's blend
    if f.num("plotSpacingVersion").is_none() {
        set("spacing_version", if f.num("dualBlendMode").is_some() { 0.0 } else { 1.0 });
    }
    let mut switches =
        (f.flag("renderingRecursiveMixing"), f.flag("renderingMaxTransfer"), f.flag("renderingModulatedTransfer"));
    // a file from before the rendering modes numbers how it glazes (or only says whether it
    // does): the mode it drew in, its wet mix kept only by the fourth kind and by a brush that
    // doesn't glaze
    f.ask("dynamicsGlaze");
    match f.first(&["dynamicsRenderType", "dynamicsGlazeType"]).map(|t| t.round() as i64) {
        Some(kind @ 0..=3) => {
            switches = match kind {
                1 => (false, false, false),
                2 => (false, true, false),
                _ => (true, false, false),
            };
            if kind < 3 {
                set("wet_dilution", 0.0);
            }
        }
        Some(_) => {}
        None => {
            if let Some(glazed) = f.num("dynamicsGlaze").map(|g| g >= 0.5) {
                switches = if glazed { (false, false, false) } else { (true, false, false) };
                if glazed {
                    set("wet_dilution", 0.0);
                }
            }
        }
    }
    if let Some(mode) = RENDERING.iter().position(|&r| r == switches) {
        set("rendering_mode", mode as f32);
    }
    // the classic taper is the old one; a file from before there was another, its taper set but
    // no version said, has the old one
    if let Some(v) = f.num("taperVersion") {
        set("classic_taper", if v < 0.5 { 1.0 } else { 0.0 });
    } else if f.num("taperStartLength").is_some() || f.num("taperEndLength").is_some() {
        set("classic_taper", 1.0);
    }
    for (control, on, mode) in [
        ("shape_filtering", "shapeFilter", "shapeFilterMode"),
        ("grain_filtering", "textureFilter", "textureFilterMode"),
    ] {
        if f.num(on).is_some() {
            // none, classic, improved (the kind is asked for with the switch: with the filter off it
            // matters to nothing, and isn't a setting this reader leaves unread)
            let (filtered, classic) = (f.flag(on), f.flag(mode));
            set(
                control,
                if !filtered {
                    0.0
                } else if classic {
                    1.0
                } else {
                    2.0
                },
            );
        }
    }
    // blend modes by the layers' numbering, the newest key first; a brush's also behind
    let blend = |keys: &[&str]| {
        f.first(keys).map(|n| match n.round() as i64 {
            BEHIND_NUMBER => BRUSH_BEHIND,
            n => crate::native::blend_from(n).id(),
        })
    };
    if let Some(m) = blend(&["extendedBlend2", "extendedBlend", "blendMode"]) {
        set("blend_mode", m as f32);
    }
    // a grain also blends by its own two modes, numbered past the layers' (a file from before
    // Darken was renumbered has it as 19)
    if let Some(n) = f.first(&["grainBlendModeExtended", "grainBlendMode"]) {
        let n = match n.round() as i64 {
            OLD_DARKEN => DARKEN,
            n => n,
        };
        let own = [GRAIN_HEIGHT, GRAIN_LINEAR_HEIGHT].into_iter().find(|&m| i64::from(m) == n);
        set("grain_blend", own.unwrap_or_else(|| crate::native::blend_from(n).id()) as f32);
    }
    if let Some(m) = blend(&["burntEdgesBlendModeExtended", "burntEdgesBlendMode"]) {
        set("burnt_blend", m as f32);
    }
    // the editors' turns of their images, as an orientation (1 none, 2 a half turn, 3 and 4 a
    // quarter turn one way and the other; the grain's two quarter turns the other way round from
    // the shape's): the grain's kept (half turns, -1..1), the shape's added to its angle
    let orientation = |keys: &[&str]| f.first(keys).map_or(1, |n| n.round() as i64);
    // the grain's own key first; a file with only the older one and a grain fixed to the canvas
    // had that grain drawn a quarter turn round and not inverted, as it is read again here
    let older_grain = f.num("grainOrientation").is_none()
        && f.num("textureOrientation").is_some()
        && f.num("textureApplication").is_some_and(|v| v.round() as i64 == 1);
    let grain_orientation = if older_grain {
        match orientation(&["textureOrientation"]) {
            1 => 3,
            2 => 4,
            3 => 2,
            _ => 1,
        }
    } else {
        orientation(&["grainOrientation", "textureOrientation"])
    };
    let grain_turns = match grain_orientation {
        2 => 1.0,
        3 => -0.5,
        4 => 0.5,
        _ => 0.0,
    };
    if grain_turns != 0.0 {
        set("grain_turn", grain_turns);
    }
    let shape_turn = match orientation(&["shapeOrientation"]) {
        2 => std::f32::consts::PI,
        3 => std::f32::consts::FRAC_PI_2,
        4 => -std::f32::consts::FRAC_PI_2,
        _ => 0.0,
    };
    // how a dual brush's two strokes combine: as the layers' modes number, or by the grain's own
    // (Add, which a second no longer combines by, as Normal; an older Darken renumbered)
    if let Some(n) = f.first(&["dualBlendModeExtended", "dualBlendMode"]) {
        let n = match n.round() as i64 {
            OLD_ADD => 0,
            OLD_DARKEN => DARKEN,
            n => n,
        };
        let own = [GRAIN_HEIGHT, GRAIN_LINEAR_HEIGHT].into_iter().find(|&m| i64::from(m) == n);
        set("dual_blend", own.unwrap_or_else(|| crate::native::blend_from(n).id()) as f32);
    }
    // an image of the brush's own is in the file by a name of its own (its path then null), or
    // by the name its path gives; else the path names a stock image. One that is there but can't be
    // taken (past the limits, damaged) is told of, not passed over.
    let mut texture = |role: Role, path: &str, own: &str, inverted: bool| match f.text(path) {
        None => match fetch(zip, &format!("{prefix}{own}"), MOST_IMAGE) {
            Fetched::Got(bytes) => Texture::Image { bytes, inverted },
            Fetched::Absent => Texture::None,
            Fetched::Refused(why) => {
                problems.push(Problem::Image(role, why));
                Texture::None
            }
        },
        Some(name) => {
            let file = name.rsplit('/').next().unwrap_or(&name);
            let found = [format!("{prefix}{name}"), format!("{prefix}{file}")]
                .iter()
                .map(|n| fetch(zip, n, MOST_IMAGE))
                .find(|got| !matches!(got, Fetched::Absent));
            match found {
                Some(Fetched::Got(bytes)) => Texture::Image { bytes, inverted },
                Some(Fetched::Refused(why)) => {
                    problems.push(Problem::Image(role, why));
                    Texture::Stock { name, inverted }
                }
                _ => Texture::Stock { name, inverted },
            }
        }
    };
    let shape = texture(Role::Shape, "bundledShapePath", "Shape.png", f.flag("shapeInverted"));
    let grain = texture(Role::Grain, "bundledGrainPath", "Grain.png", f.flag("textureInverted") && !older_grain);
    let metallic = texture(Role::Metallic, "bundledMetallicPath", "Metallic.png", f.flag("metallicGrainInverted"));
    let roughness = texture(Role::Roughness, "bundledRoughnessPath", "Roughness.png", f.flag("roughnessGrainInverted"));
    // sizes are kept as the size the slider sets (its place to the power of its curve)
    let place = |v: Vec<f32>| v.into_iter().map(|s| s.max(0.0).powf(1.0 / SIZE_CURVE)).collect::<Vec<f32>>();
    let notches = Notches {
        sizes: ["savedPaintSizes", "savedSmudgeSizes", "savedEraseSizes"].map(|k| place(f.reals(k))),
        opacities: ["savedPaintOpacities", "savedSmudgeOpacities", "savedEraseOpacities"].map(|k| f.reals(k)),
    };
    let mut pressure_curves: Vec<(PressureCurve, Vec<Vec2>)> =
        PRESSURE_CURVES.iter().filter_map(|&(kind, key)| Some((kind, f.curve(key)?))).collect();
    // a file from before the linear jitter had its own keys: it follows the lateral one's curve
    if f.num("plotJitterLongitudinal").is_none()
        && !pressure_curves.iter().any(|(k, _)| *k == PressureCurve::LinearJitter)
        && let Some((_, c)) = pressure_curves.iter().find(|(k, _)| *k == PressureCurve::LateralJitter)
    {
        pressure_curves.push((PressureCurve::LinearJitter, c.clone()));
    }
    // a dual brush's own files, if the folder has any: one that is there and won't read is told of
    let secondary = if prefix.ends_with(SECONDARY) {
        None
    } else {
        match read_in(zip, &format!("{prefix}{SECONDARY}")) {
            Ok(second) => Some(Box::new(second)),
            Err(Failure::Missing) => None,
            Err(why) => {
                problems.push(Problem::Second(why));
                None
            }
        }
    };
    let mut file = BrushFile {
        name: f.text("name").unwrap_or_else(|| "Imported Brush".to_owned()),
        author: f.text("authorName").unwrap_or_default(),
        settings,
        max_size: f.num("maxSize").unwrap_or(1.0) as f32,
        min_size: f.num("minSize").map(|v| v as f32),
        // with the shape editor's turn of its image
        shape_angle: f.num("shapeAngle").unwrap_or(0.0) as f32 + shape_turn,
        pressure_curve: f.curve("dynamicsPressureOverall").filter(|c| !is_straight(c)),
        size_curve: f.curve("dynamicsPressureSizeCurve").filter(|c| !is_straight(c)),
        opacity_curve: f.curve("dynamicsPressureOpacityCurve").filter(|c| !is_straight(c)),
        pressure_curves,
        shape,
        grain,
        metallic,
        roughness,
        sliders: SLIDERS.map(|(size, opacity)| {
            let (size, opacity) = (f.num(size)?, f.num(opacity)?);
            (size.is_finite() && opacity.is_finite())
                .then(|| [(size.clamp(0.0, 1.0) as f32).powf(1.0 / SIZE_CURVE), opacity.clamp(0.0, 1.0) as f32])
        }),
        notches,
        thumbnail: get(zip, &format!("{prefix}QuickLook/Thumbnail.png"), MOST_IMAGE),
        author_picture: get(zip, &format!("{prefix}{AUTHOR_PICTURE}"), MOST_IMAGE),
        signature: get(zip, &format!("{prefix}{SIGNATURE}"), MOST_IMAGE),
        secondary,
        engine: get(zip, &format!("{prefix}{ENGINE_KEY}"), MOST_ENGINE_KEY)
            .and_then(|key| String::from_utf8(key).ok())
            .filter(|key| !key.is_empty() && key.len() <= MOST_ENGINE_KEY)
            .zip(get(zip, &format!("{prefix}{ENGINE_DATA}"), MOST_ENGINE_DATA)),
        problems,
        carried: Vec::new(),
        unread: Vec::new(),
    };
    // last, once everything else has been asked for: what is left is what nothing here reads
    (file.carried, file.unread) = carry(&f);
    // a blend number that no mode here has is read as Normal: the setting is lost, and said to be
    for (keys, behind) in [
        (&["extendedBlend2", "extendedBlend", "blendMode"][..], true),
        (&["burntEdgesBlendModeExtended", "burntEdgesBlendMode"][..], true),
        (&["grainBlendModeExtended", "grainBlendMode"][..], false),
        (&["dualBlendModeExtended", "dualBlendMode"][..], false),
    ] {
        let Some((key, n)) = keys.iter().find_map(|k| f.num(k).map(|n| (*k, n.round() as i64))) else {
            continue;
        };
        let own = !behind && [GRAIN_HEIGHT, GRAIN_LINEAR_HEIGHT].iter().any(|&m| i64::from(m) == n);
        let older = n == OLD_DARKEN || (keys.first().is_some_and(|k| k.starts_with("dual")) && n == OLD_ADD);
        if !own && !older && !(behind && n == BEHIND_NUMBER) && !crate::native::blend_known(n) {
            file.unread.push(format!("{key}={n} (no such blend mode here: drawn as Normal)"));
        }
    }
    Ok(file)
}

/// The settings of the file nothing here asked for, split into those kept as the file had them and
/// those that can't be (not plain values, or past the limits): the names of the latter.
fn carry(f: &Fields<'_>) -> (Vec<(String, Carried)>, Vec<String>) {
    let mut carried = Vec::new();
    let mut left = Vec::new();
    for key in f.unread() {
        // (a name that isn't plain text of a sensible length isn't written back either)
        let name_ok = !key.is_empty() && key.len() <= Carried::MOST_TEXT && !key.chars().any(char::is_control);
        match carried_value(&f.root, &key).filter(|v| name_ok && v.is_sound()) {
            Some(value) if carried.len() < Carried::MOST_SETTINGS => carried.push((key, value)),
            _ => left.push(key),
        }
    }
    (carried, left)
}

/// The plain value of `key` of an archived object: a switch, a number, a text, nothing, or an object
/// whose fields are each one of those. None for anything else (a list, a picture, a date, an object
/// holding objects).
fn carried_value(object: &Object<'_>, key: &str) -> Option<Carried> {
    if object.is_null(key) {
        return Some(Carried::Null);
    }
    match object.raw(key)? {
        Value::Dict(_) => {
            let inner = object.object(key)?;
            let classes = inner.class_chain();
            let mut fields = Vec::new();
            for name in inner.keys().into_iter().filter(|k| !k.starts_with('$')) {
                // (a field holding an object isn't plain)
                if matches!(inner.raw(name), Some(Value::Dict(_) | Value::Array(_))) {
                    return None;
                }
                fields.push((name.to_owned(), carried_value(&inner, name)?));
            }
            Some(Carried::Object { classes, fields })
        }
        Value::Bool(b) => Some(Carried::Bool(*b)),
        Value::Int(i) => Some(Carried::Int(*i)),
        Value::Real(r) => Some(Carried::Real(*r)),
        Value::String(s) if s == "$null" => Some(Carried::Null),
        Value::String(s) => Some(Carried::Text(s.clone())),
        _ => None,
    }
}

fn is_straight(points: &[Vec2]) -> bool {
    points.iter().all(|p| (p.x - p.y).abs() < 1e-3)
}

/// The images and pictures a brush file carries beside the settings.
pub struct Pictures<'a> {
    /// The shape (PNG): the brush's image, or its round tip drawn.
    pub shape_png: &'a [u8],
    /// The grain (PNG), or none for no grain.
    pub grain_png: Option<&'a [u8]>,
    /// The metalness and roughness sources (PNG), or none for the amount all over.
    pub metallic_png: Option<&'a [u8]>,
    pub roughness_png: Option<&'a [u8]>,
    /// The brush's preview stroke (PNG).
    pub thumbnail_png: &'a [u8],
    /// Its author's picture and signature (PNG), if it has them.
    pub author_png: Option<&'a [u8]>,
    pub signature_png: Option<&'a [u8]>,
    /// A dual brush's second's pictures (its preview left empty).
    pub secondary: Option<Box<Pictures<'a>>>,
}

/// Where a brush's folder keeps its author's picture and signature.
/// The keys of the size and opacity sliders' places for painting, smudging, erasing and cloning
/// (the size as the size it sets: its place to the power of its curve). Only the first three are
/// in every brush file; a brush that has not been cloned with has no clone keys.
const SLIDERS: [(&str, &str); 4] = [
    ("paintSize", "paintOpacity"),
    ("smudgeSize", "smudgeOpacity"),
    ("eraseSize", "eraseOpacity"),
    ("cloneSize", "cloneOpacity"),
];

const AUTHOR_PICTURE: &str = "AuthorPicture/AuthorPicture.png";
/// Where a brush's folder keeps the brush engine that draws it, and its data for it.
const ENGINE_KEY: &str = "Engine/Key.txt";
const ENGINE_DATA: &str = "Engine/Data.bin";
/// The most bytes of an engine's name.
const MOST_ENGINE_KEY: usize = 256;
/// The folder a dual brush's second is kept in, beside the first's files.
const SECONDARY: &str = "Sub01/";
const SIGNATURE: &str = "Signature/SignaturePicture.png";

/// Writes `brush` as a brush file by `author`, with `pictures`.
pub fn write(brush: &Brush, author: &str, pictures: &Pictures<'_>) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    add_brush(&mut zip, "", brush, author, pictures);
    zip.finish()
}

/// Writes a set file named `name` of `brushes` (each with its author and pictures), each in a
/// folder named by `id`.
pub fn write_set(name: &str, brushes: &[(&Brush, &str, Pictures<'_>)], id: impl Fn(usize) -> String) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    let folders: Vec<String> = (0..brushes.len()).map(id).collect();
    let mut list = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n\t<key>brushes</key>\n\t<array>\n",
    );
    for f in &folders {
        list.push_str(&format!("\t\t<string>{}</string>\n", escape(f)));
    }
    list.push_str(&format!("\t</array>\n\t<key>name</key>\n\t<string>{}</string>\n</dict>\n</plist>\n", escape(name)));
    zip.add("brushset.plist", list.as_bytes());
    for ((brush, author, pictures), folder) in brushes.iter().zip(&folders) {
        add_brush(&mut zip, &format!("{folder}/"), brush, author, pictures);
    }
    zip.finish()
}

/// A carried value as an archive's: plain values inline, an object as an object of its classes.
fn carried_to_archive(b: &mut Builder, value: &Carried) -> Value {
    match value {
        Carried::Null => Builder::null(),
        Carried::Bool(v) => Value::Bool(*v),
        Carried::Int(v) => Value::Int(*v),
        Carried::Real(v) => Value::Real(*v),
        Carried::Text(v) => b.string(v),
        Carried::Object { classes, fields } => {
            let made: Vec<(String, Value)> =
                fields.iter().map(|(k, v)| (k.clone(), carried_to_archive(b, v))).collect();
            let refs: Vec<(&str, Value)> = made.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
            let chain: Vec<&str> = classes.iter().map(String::as_str).collect();
            b.object(&chain, refs)
        }
    }
}

/// A brush's files into `zip` under `prefix`.
fn add_brush(zip: &mut ZipWriter, prefix: &str, brush: &Brush, author: &str, pictures: &Pictures<'_>) {
    let mut b = Builder::new();
    let root = b.reserve();
    let mut fields: Vec<(String, Value)> = Vec::new();
    let mut put = |key: &str, v: Value| fields.push((key.to_owned(), v));
    let name = b.string(&brush.name);
    put("name", name);
    let author_name = b.string(author);
    put("authorName", author_name);
    put("version", Value::Int(4));
    put("maxSize", Value::Real(f64::from(brush.max_size / brush.size_unit())));
    put("minSize", Value::Real(f64::from(brush.min_size / brush.size_unit())));
    for &(control, key, kept) in PLAIN {
        put(key, to_file(kept, brush.setting(control)));
    }
    let count = 1.0 + (brush.setting("count") * (crate::studio::MAX_COUNT as f32 - 1.0)).round();
    put("shapeCount", Value::Real(f64::from(count / 16.0)));
    let style = brush.setting("input_style").round();
    put("shapeAzimuth", Value::Bool(style >= 1.0));
    put("shapeRoll", Value::Bool(style >= 2.0));
    let (recursive, max, modulated) = RENDERING
        .get(brush.setting("rendering_mode").round().clamp(0.0, 5.0) as usize)
        .copied()
        .unwrap_or(RENDERING[5]);
    put("renderingRecursiveMixing", Value::Bool(recursive));
    put("renderingMaxTransfer", Value::Bool(max));
    put("renderingModulatedTransfer", Value::Bool(modulated));
    put("taperVersion", Value::Int(if brush.setting("classic_taper") >= 0.5 { 0 } else { 1 }));
    for (control, on, mode) in [
        ("shape_filtering", "shapeFilter", "shapeFilterMode"),
        ("grain_filtering", "textureFilter", "textureFilterMode"),
    ] {
        let v = brush.setting(control).round();
        put(on, Value::Bool(v >= 1.0));
        put(mode, Value::Int(i64::from(v == 1.0)));
    }
    let number = |control: &str| {
        let id = brush.setting(control).round().max(0.0) as u32;
        if id == BRUSH_BEHIND {
            return BEHIND_NUMBER;
        }
        crate::native::blend_to(BlendMode::from_id(id).unwrap_or(BlendMode::Normal))
    };
    let mode = number("blend_mode");
    let (oldest, older) = crate::native::older_blends(mode);
    put("blendMode", Value::Int(oldest));
    put("extendedBlend", Value::Int(older));
    put("extendedBlend2", Value::Int(mode));
    let grain_blend = match brush.setting("grain_blend").round() as u32 {
        own @ (GRAIN_HEIGHT | GRAIN_LINEAR_HEIGHT) => i64::from(own),
        _ => number("grain_blend"),
    };
    put("grainBlendMode", Value::Int(crate::native::older_blends(grain_blend).1));
    put("grainBlendModeExtended", Value::Int(grain_blend));
    let burnt = number("burnt_blend");
    put("burntEdgesBlendMode", Value::Int(crate::native::older_blends(burnt).1));
    put("burntEdgesBlendModeExtended", Value::Int(burnt));
    if brush.secondary.is_some() || brush.extra.contains_key("dual_blend") {
        let dual = match brush.setting("dual_blend").round() as u32 {
            own @ (GRAIN_HEIGHT | GRAIN_LINEAR_HEIGHT) => i64::from(own),
            _ => number("dual_blend"),
        };
        put("dualBlendMode", Value::Int(crate::native::older_blends(dual).1));
        put("dualBlendModeExtended", Value::Int(dual));
    }
    put("shapeAngle", Value::Real(f64::from(brush.shape.rotation)));
    let grain_turn = brush.setting("grain_turn");
    if grain_turn != 0.0 {
        let orientation = if grain_turn < 0.0 {
            3
        } else if grain_turn < 1.0 {
            4
        } else {
            2
        };
        put("textureOrientation", Value::Int(orientation));
        put("grainOrientation", Value::Int(orientation));
    }
    // a stock image as the brush's file named it; otherwise the image is its own, the file by
    // its own name
    for (stock, path, inverted) in [
        (&brush.stock.shape, "bundledShapePath", "shapeInverted"),
        (&brush.stock.grain, "bundledGrainPath", "textureInverted"),
        (&brush.stock.metallic, "bundledMetallicPath", "metallicGrainInverted"),
        (&brush.stock.roughness, "bundledRoughnessPath", "roughnessGrainInverted"),
    ] {
        match stock {
            Some(s) => {
                let name = b.string(&s.name);
                put(path, name);
                put(inverted, Value::Bool(s.inverted));
            }
            None => {
                put(path, Builder::null());
                put(inverted, Value::Bool(false));
            }
        }
    }
    // the pressure response, its own curves for the size and the opacity, and those the brush has
    // for its other controls
    let others = brush.pressure_curves.iter().map(|(kind, c)| (pressure_curve_key(kind), c));
    for (key, c) in [
        ("dynamicsPressureOverall", &brush.pressure_curve),
        ("dynamicsPressureSizeCurve", &brush.size_curve),
        ("dynamicsPressureOpacityCurve", &brush.opacity_curve),
    ]
    .into_iter()
    .chain(others)
    {
        let points: Vec<Value> = c.points().iter().map(|p| b.string(&format!("{{{:.6}, {:.6}}}", p.x, p.y))).collect();
        let list = b.array(points, true);
        let curve = b.object(&["ValkyrieMagnitudinalCurve", "NSObject"], vec![("points", list)]);
        put(key, curve);
    }
    // the sliders' notches
    for (k, tool) in ["Paint", "Smudge", "Erase"].iter().enumerate() {
        for (kind, lists, curve) in
            [("Sizes", &brush.notches.sizes, SIZE_CURVE), ("Opacities", &brush.notches.opacities, 1.0)]
        {
            let values = lists
                .get(k)
                .map_or(Vec::new(), |l| l.iter().map(|v| Value::Real(f64::from(v.max(0.0).powf(curve)))).collect());
            let array = b.array(values, false);
            put(&format!("saved{tool}{kind}"), array);
        }
    }
    // where its sliders stand: as kept, else where they start (its preview size, fully opaque)
    let start = [brush.setting("preview_size").clamp(0.0, 1.0).powf(1.0 / SIZE_CURVE), 1.0];
    for (at, ((size, opacity), slider)) in SLIDERS.iter().zip(brush.sliders).enumerate() {
        // cloning's are written once they were set: a brush never cloned with has none, as a file
        // made without them
        if at == crate::brush::Notches::CLONE_SLIDERS && slider.is_none() {
            continue;
        }
        let [place, alpha] = slider.unwrap_or(start);
        put(size, Value::Real(f64::from(place.clamp(0.0, 1.0).powf(SIZE_CURVE))));
        put(opacity, Value::Real(f64::from(alpha.clamp(0.0, 1.0))));
    }
    // what its file held that no control here is for, as the file had it (a key written above is
    // this app's, and wins)
    for (key, value) in brush.carried.iter().filter(|(_, v)| v.is_sound()) {
        if !fields.iter().any(|(k, _)| k == key) {
            let v = carried_to_archive(&mut b, value);
            fields.push((key.clone(), v));
        }
    }
    let refs: Vec<(&str, Value)> = fields.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    b.fill(&root, &["SilicaBrush", "ValkyrieBrush", "NSObject"], refs);
    let archive = b.finish(root);
    zip.add(&format!("{prefix}Brush.archive"), &archive);
    zip.add(&format!("{prefix}Shape.png"), pictures.shape_png);
    for (name, png) in [
        ("Grain.png", pictures.grain_png),
        ("Metallic.png", pictures.metallic_png),
        ("Roughness.png", pictures.roughness_png),
    ] {
        if let Some(png) = png {
            zip.add(&format!("{prefix}{name}"), png);
        }
    }
    // (a dual brush's second has no preview of its own)
    if !pictures.thumbnail_png.is_empty() {
        zip.add(&format!("{prefix}QuickLook/Thumbnail.png"), pictures.thumbnail_png);
    }
    for (path, png) in [(AUTHOR_PICTURE, pictures.author_png), (SIGNATURE, pictures.signature_png)] {
        if let Some(png) = png {
            zip.add(&format!("{prefix}{path}"), png);
        }
    }
    if let Some(engine) = &brush.engine {
        zip.add(&format!("{prefix}{ENGINE_KEY}"), engine.engine.as_bytes());
        zip.add(&format!("{prefix}{ENGINE_DATA}"), &engine.data);
    }
    if let (Some(second), Some(pictures)) = (&brush.secondary, &pictures.secondary) {
        add_brush(zip, &format!("{prefix}{SECONDARY}"), second, author, pictures);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plist;

    #[test]
    fn conversions_go_both_ways() {
        for kept in
            [Kept::Same, Kept::Curve(2.0), Kept::Curve(3.0), Kept::Times(10.0), Kept::Squared16, Kept::Complement]
        {
            for c in [0.0f32, 0.17, 0.5, 1.0] {
                let back = to_control(kept, to_file(kept, c).as_real().unwrap());
                assert!((back - c).abs() < 1e-5, "{kept:?} {c} {back}");
            }
        }
        // the studio's spacing and grain scale as the file keeps them
        assert!((to_control(Kept::Curve(2.0), 0.042) - 0.1727).abs() < 1e-3);
        assert!((to_control(Kept::Squared16, 1.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn a_brush_survives_a_round_trip() {
        let mut brush =
            crate::library::library().into_iter().flat_map(|s| s.brushes).find(|b| b.name == "Flat Brush").unwrap();
        brush.set_setting("spacing", 0.3);
        brush.set_setting("rendering_mode", 3.0);
        brush.set_setting("blend_mode", BlendMode::Multiply.id() as f32);
        brush.set_setting("count", 4.0 / 15.0);
        brush.set_setting("wet_pull", 0.6);
        brush.set_setting("input_style", 1.0);
        brush.set_setting("metallic_amount", 0.7);
        brush.set_setting("roughness_scale", 0.3);
        brush.notches.sizes[0] = vec![0.25, 0.5];
        brush.size_curve = crate::curve::Curve::new(&[Vec2::new(0.0, 0.0), Vec2::new(0.42, 0.2), Vec2::new(1.0, 1.0)]);
        let file = write(
            &brush,
            "Someone",
            &Pictures {
                shape_png: b"shape",
                grain_png: Some(b"grain"),
                metallic_png: Some(b"metal"),
                roughness_png: None,
                thumbnail_png: b"thumb",
                author_png: Some(b"face"),
                signature_png: None,
                secondary: None,
            },
        );
        let back = read(&file).unwrap();
        assert_eq!(back.name, "Flat Brush");
        assert_eq!(back.author, "Someone");
        assert_eq!(back.author_picture.as_deref(), Some(&b"face"[..]));
        assert_eq!(back.signature, None);
        assert_eq!(back.shape, Texture::Image { bytes: b"shape".to_vec(), inverted: false });
        assert_eq!(back.grain, Texture::Image { bytes: b"grain".to_vec(), inverted: false });
        assert_eq!(back.metallic, Texture::Image { bytes: b"metal".to_vec(), inverted: false });
        assert_eq!(back.roughness, Texture::None);
        assert_eq!(back.notches.sizes[0], vec![0.25, 0.5]);
        let size_curve = back.size_curve.as_ref().unwrap();
        assert!((size_curve[1] - Vec2::new(0.42, 0.2)).length() < 1e-5);
        assert!(back.opacity_curve.is_none());
        assert!((back.shape_angle - brush.shape.rotation).abs() < 1e-6);
        let mut again = Brush::round_pen();
        for (k, v) in &back.settings {
            again.set_setting(k, *v);
        }
        set_sizes(&mut again, back.max_size, back.min_size);
        for key in [
            "spacing",
            "rendering_mode",
            "blend_mode",
            "count",
            "wet_pull",
            "input_style",
            "shape_rotation",
            "max_size",
            "min_size",
            "flow",
            "pressure_size",
            "grain_scale",
            "metallic_amount",
            "roughness_amount",
            "roughness_scale",
            "metallic_scale",
        ] {
            assert!(
                (again.setting(key) - brush.setting(key)).abs() < 1e-3,
                "{key}: {} {}",
                again.setting(key),
                brush.setting(key)
            );
        }
    }

    #[test]
    fn the_rolls_attack_and_the_pressures_roundness_and_size_switch_go_out_again() {
        let pictures = Pictures {
            shape_png: b"s",
            grain_png: None,
            metallic_png: None,
            roughness_png: None,
            thumbnail_png: b"t",
            author_png: None,
            signature_png: None,
            secondary: None,
        };
        let keys = ["attack_roll", "pressure_size_clamped", "pressure_roundness_max"];
        let values = |back: &BrushFile| keys.map(|key| back.settings.iter().find(|(k, _)| k == key).map(|(_, v)| *v));
        // a brush made here writes them as the files' own brushes have them: off, off and 1
        let plain = read(&write(&Brush::round_pen(), "", &pictures)).unwrap();
        assert_eq!(values(&plain), [Some(0.0), Some(0.0), Some(1.0)]);
        // one that had them keeps them, and writes them again
        let mut brush = Brush::round_pen();
        for (k, v) in keys.into_iter().zip([1.0, 1.0, 0.4]) {
            brush.set_setting(k, v);
        }
        let back = read(&write(&brush, "", &pictures)).unwrap();
        assert_eq!(values(&back), [Some(1.0), Some(1.0), Some(0.4)]);
        let mut again = Brush::round_pen();
        for (k, v) in &back.settings {
            again.set_setting(k, *v);
        }
        assert_eq!(keys.map(|k| again.setting(k)), [1.0, 1.0, 0.4]);
    }

    #[test]
    fn a_dual_brush_s_blend_mode_is_kept_whatever_its_number() {
        // a layer mode past Multiply and the grain's own heights, as the setting and as read
        for mode in [BlendMode::ColorBurn.id(), BlendMode::Divide.id(), GRAIN_HEIGHT, GRAIN_LINEAR_HEIGHT] {
            let mut brush = Brush::round_pen();
            brush.set_setting("dual_blend", mode as f32);
            assert_eq!(brush.setting("dual_blend"), mode as f32);
            let pictures = Pictures {
                shape_png: b"s",
                grain_png: None,
                metallic_png: None,
                roughness_png: None,
                thumbnail_png: b"t",
                author_png: None,
                signature_png: None,
                secondary: None,
            };
            let back = read(&write(&brush, "", &pictures)).unwrap();
            let mut again = Brush::round_pen();
            for (k, v) in &back.settings {
                again.set_setting(k, *v);
            }
            assert_eq!(again.setting("dual_blend"), mode as f32);
        }
    }

    #[test]
    fn grain_blend_modes_survive_a_round_trip() {
        // the grain's own height modes past the layers' as well as a layer mode
        for mode in [GRAIN_HEIGHT, GRAIN_LINEAR_HEIGHT, BlendMode::ColorBurn.id()] {
            let mut brush = Brush::round_pen();
            brush.set_setting("grain_blend", mode as f32);
            let pictures = Pictures {
                shape_png: b"s",
                grain_png: None,
                metallic_png: None,
                roughness_png: None,
                thumbnail_png: b"t",
                author_png: None,
                signature_png: None,
                secondary: None,
            };
            let back = read(&write(&brush, "", &pictures)).unwrap();
            let read_mode = back.settings.iter().find(|(k, _)| k == "grain_blend").map(|(_, v)| *v);
            assert_eq!(read_mode, Some(mode as f32));
            let mut again = Brush::round_pen();
            again.set_setting("grain_blend", read_mode.unwrap());
            assert_eq!(again.setting("grain_blend"), mode as f32);
        }
    }

    #[test]
    fn a_brush_that_doesnt_say_which_taper_it_has_is_written_with_the_newer_one() {
        let pictures = Pictures {
            shape_png: b"s",
            grain_png: None,
            metallic_png: None,
            roughness_png: None,
            thumbnail_png: b"t",
            author_png: None,
            signature_png: None,
            secondary: None,
        };
        let classic_of = |brush: &Brush| {
            let back = read(&write(brush, "", &pictures)).unwrap();
            back.settings.iter().rev().find(|(k, _)| k == "classic_taper").map(|(_, v)| *v)
        };
        // as it draws and as the studio shows it
        let mut brush = Brush::round_pen();
        assert!(!brush.extra.contains_key("classic_taper"));
        assert_eq!(brush.setting("classic_taper"), 0.0);
        assert_eq!(classic_of(&brush), Some(0.0));
        brush.set_setting("classic_taper", 1.0);
        assert_eq!(classic_of(&brush), Some(1.0));
    }

    #[test]
    fn behind_survives_a_round_trip() {
        // the brush's and its burnt edges' blend modes, as brush files number them
        let mut brush = Brush::round_pen();
        brush.set_setting("blend_mode", BRUSH_BEHIND as f32);
        brush.set_setting("burnt_blend", BRUSH_BEHIND as f32);
        let pictures = Pictures {
            shape_png: b"s",
            grain_png: None,
            metallic_png: None,
            roughness_png: None,
            thumbnail_png: b"t",
            author_png: None,
            signature_png: None,
            secondary: None,
        };
        let back = read(&write(&brush, "", &pictures)).unwrap();
        for key in ["blend_mode", "burnt_blend"] {
            let mode = back.settings.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
            assert_eq!(mode, Some(BRUSH_BEHIND as f32), "{key}");
            let mut again = Brush::round_pen();
            again.set_setting(key, mode.unwrap());
            assert_eq!(again.setting(key), BRUSH_BEHIND as f32, "{key}");
        }
    }

    #[test]
    fn stamp_counts_read_as_stored() {
        // between sixteenths, by fifteenths: 0.1392 is three stamps
        assert_eq!(stamp_count(0.1392), 3.0);
        assert_eq!(stamp_count(0.0), 1.0);
        assert_eq!(stamp_count(2.0), 16.0);
        // what is written reads back
        for k in 1..=16u8 {
            assert_eq!(stamp_count(f64::from(k) / 16.0), f32::from(k));
        }
    }

    #[test]
    fn a_set_survives_a_round_trip() {
        let sets = crate::library::library();
        let brushes: Vec<Brush> = sets.first().unwrap().brushes.iter().take(3).cloned().collect();
        let pictures = || Pictures {
            shape_png: b"shape",
            grain_png: None,
            metallic_png: None,
            roughness_png: None,
            thumbnail_png: b"thumb",
            author_png: None,
            signature_png: None,
            secondary: None,
        };
        let list: Vec<(&Brush, &str, Pictures<'_>)> = brushes.iter().map(|b| (b, "", pictures())).collect();
        let file = write_set("Sketch & Ink", &list, |i| format!("BRUSH-{i}"));
        let (name, back) = read_set(&file).unwrap();
        assert_eq!(name, "Sketch & Ink");
        let names: Vec<&str> = back.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, brushes.iter().map(|b| b.name.as_str()).collect::<Vec<_>>());
        assert_eq!(back.first().unwrap().shape, Texture::Image { bytes: b"shape".to_vec(), inverted: false });
        assert_eq!(back.first().unwrap().grain, Texture::None);
        assert!(read_set(&write(brushes.first().unwrap(), "", &pictures())).is_none());
    }

    #[test]
    fn pressure_curves_survive_a_round_trip_straight_ones_too() {
        use crate::brush::PressureCurve;
        use crate::curve::Curve;
        let mut brush = Brush { pressure_curves: Default::default(), ..Brush::round_pen() };
        let bend = Curve::new(&[Vec2::new(0.0, 0.0), Vec2::new(0.5, 0.8), Vec2::new(1.0, 1.0)]);
        brush.pressure_curves.set(PressureCurve::Count, Some(bend));
        brush.pressure_curves.set(PressureCurve::HueJitter, Some(Curve::linear()));
        let pictures = Pictures {
            shape_png: b"s",
            grain_png: None,
            metallic_png: None,
            roughness_png: None,
            thumbnail_png: b"t",
            author_png: None,
            signature_png: None,
            secondary: None,
        };
        let back = read(&write(&brush, "", &pictures)).unwrap();
        let kinds: Vec<PressureCurve> = back.pressure_curves.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, [PressureCurve::Count, PressureCurve::HueJitter]);
        let count = &back.pressure_curves[0].1;
        assert!((count[1] - Vec2::new(0.5, 0.8)).length() < 1e-5);
    }

    #[test]
    fn the_editors_quarter_turns_turn_the_shape_and_the_grain() {
        let mut b = Builder::new();
        let root = b.reserve();
        let name = b.string("Turned");
        b.fill(
            &root,
            &["SilicaBrush", "ValkyrieBrush", "NSObject"],
            vec![
                ("name", name),
                ("shapeAngle", Value::Real(0.1)),
                ("shapeOrientation", Value::Int(2)),
                ("textureRotation", Value::Real(0.75)),
                ("textureOrientation", Value::Int(3)),
                ("grainOrientation", Value::Int(3)),
            ],
        );
        let mut zip = ZipWriter::new();
        zip.add("Brush.archive", &b.finish(root));
        let back = read(&zip.finish()).unwrap();
        // 2: a half turn
        assert!((back.shape_angle - (0.1 + std::f32::consts::PI)).abs() < 1e-5, "{}", back.shape_angle);
        // the grain's 3: a quarter turn back, kept apart from its rotation control
        let of = |key: &str| back.settings.iter().filter(|(k, _)| k == key).map(|(_, v)| *v).collect::<Vec<f32>>();
        assert_eq!(of("grain_turn"), [-0.5]);
        assert_eq!(of("grain_rotation"), [0.75]);
    }

    #[test]
    fn a_file_without_linear_jitter_keys_gives_it_the_laterals_jitter() {
        use crate::brush::PressureCurve;
        let mut b = Builder::new();
        let root = b.reserve();
        let name = b.string("Old");
        let points = vec![b.string("{0, 0}"), b.string("{0.5, 0.9}"), b.string("{1, 1}")];
        let list = b.array(points, true);
        let curve = b.object(&["ValkyrieMagnitudinalCurve", "NSObject"], vec![("points", list)]);
        b.fill(
            &root,
            &["SilicaBrush", "ValkyrieBrush", "NSObject"],
            vec![("name", name), ("plotJitter", Value::Real(0.5)), ("dynamicsPressurePlotJitterCurve", curve)],
        );
        let mut zip = ZipWriter::new();
        zip.add("Brush.archive", &b.finish(root));
        let back = read(&zip.finish()).unwrap();
        let curve = |kind| back.pressure_curves.iter().find(|(k, _)| *k == kind).map(|(_, c)| c.clone());
        assert!(curve(PressureCurve::LateralJitter).is_some());
        assert_eq!(curve(PressureCurve::LinearJitter), curve(PressureCurve::LateralJitter));
        let get = |k: &str| back.settings.iter().rev().find(|(key, _)| key == k).map(|(_, v)| *v);
        assert!(get("jitter_lateral").is_some());
        assert_eq!(get("jitter_linear"), get("jitter_lateral"));
    }

    #[test]
    fn a_file_with_its_own_linear_jitter_but_no_tilt_keys_has_its_tilt_off() {
        let mut b = Builder::new();
        let root = b.reserve();
        let name = b.string("Newer");
        b.fill(
            &root,
            &["SilicaBrush", "ValkyrieBrush", "NSObject"],
            vec![
                ("name", name),
                ("plotJitterLongitudinal", Value::Real(0.2)),
                ("plotJitterTilt", Value::Bool(true)),
                ("plotJitterTiltAngle", Value::Real(0.6)),
                ("dynamicsTiltAngle", Value::Real(0.3)),
            ],
        );
        let mut zip = ZipWriter::new();
        zip.add("Brush.archive", &b.finish(root));
        let back = read(&zip.finish()).unwrap();
        let get = |k: &str| back.settings.iter().rev().find(|(key, _)| key == k).map(|(_, v)| *v);
        assert_eq!(get("jitter_linear_tilt"), Some(0.0));
        assert_eq!(get("jitter_linear_tilt_angle"), Some(0.3));
        assert_eq!(get("jitter_lateral_tilt"), Some(1.0));
    }

    #[test]
    fn a_file_without_pen_taper_keys_tapers_a_pen_as_touch() {
        let mut b = Builder::new();
        let root = b.reserve();
        let name = b.string("Old");
        b.fill(
            &root,
            &["SilicaBrush", "ValkyrieBrush", "NSObject"],
            vec![("name", name), ("taperStartLength", Value::Real(0.4)), ("pencilTaperEndLength", Value::Real(0.2))],
        );
        let mut zip = ZipWriter::new();
        zip.add("Brush.archive", &b.finish(root));
        let back = read(&zip.finish()).unwrap();
        let get = |k: &str| back.settings.iter().rev().find(|(key, _)| key == k).map(|(_, v)| *v);
        assert_eq!(get("pen_taper_start"), Some(0.4));
        assert_eq!(get("touch_taper_start"), Some(0.4));
        // its own key wins
        assert_eq!(get("pen_taper_end"), Some(0.2));
        // its taper set with no version: from before there was more than the classic one
        assert_eq!(get("classic_taper"), Some(1.0));
    }

    #[test]
    fn a_file_says_which_taper_it_has_or_has_none() {
        let read_with = |fields: Vec<(&str, Value)>| {
            let mut b = Builder::new();
            let root = b.reserve();
            let name = b.string("Brush");
            let mut all = vec![("name", name)];
            all.extend(fields);
            b.fill(&root, &["SilicaBrush", "ValkyrieBrush", "NSObject"], all);
            let mut zip = ZipWriter::new();
            zip.add("Brush.archive", &b.finish(root));
            let back = read(&zip.finish()).unwrap();
            back.settings.iter().rev().find(|(key, _)| key == "classic_taper").map(|(_, v)| *v)
        };
        let taper = || ("taperEndLength", Value::Real(1.0));
        assert_eq!(read_with(vec![taper(), ("taperVersion", Value::Int(1))]), Some(0.0));
        assert_eq!(read_with(vec![taper(), ("taperVersion", Value::Int(0))]), Some(1.0));
        assert_eq!(read_with(vec![taper()]), Some(1.0));
        // no taper set at all: left as the brush it starts from has it
        assert_eq!(read_with(vec![]), None);
    }

    #[test]
    fn an_old_files_glaze_type_picks_its_rendering_mode() {
        let mode_and_dilution = |extra: Vec<(&str, Value)>| {
            let mut b = Builder::new();
            let root = b.reserve();
            let name = b.string("Old");
            let mut fields = vec![("name", name), ("dynamicsMix", Value::Real(0.8))];
            fields.extend(extra);
            b.fill(&root, &["SilicaBrush", "NSObject"], fields);
            let mut zip = ZipWriter::new();
            zip.add("Brush.archive", &b.finish(root));
            let back = read(&zip.finish()).unwrap();
            let get = |k: &str| back.settings.iter().rev().find(|(key, _)| key == k).map(|(_, v)| *v);
            (get("rendering_mode"), get("wet_dilution"))
        };
        // light glaze, intense glaze and intense blending, the paint's mixing cleared but for the
        // last kind
        assert_eq!(mode_and_dilution(vec![("dynamicsGlazeType", Value::Int(2))]), (Some(0.0), Some(0.0)));
        assert_eq!(mode_and_dilution(vec![("dynamicsGlazeType", Value::Int(1))]), (Some(2.0), Some(0.0)));
        assert_eq!(mode_and_dilution(vec![("dynamicsGlazeType", Value::Int(0))]), (Some(5.0), Some(0.0)));
        assert_eq!(mode_and_dilution(vec![("dynamicsGlazeType", Value::Int(3))]), (Some(5.0), Some(0.8)));
        // the render type before the glaze type; a switch alone
        let both = vec![("dynamicsRenderType", Value::Int(2)), ("dynamicsGlazeType", Value::Int(1))];
        assert_eq!(mode_and_dilution(both).0, Some(0.0));
        assert_eq!(mode_and_dilution(vec![("dynamicsGlaze", Value::Bool(false))]), (Some(5.0), Some(0.8)));
        assert_eq!(mode_and_dilution(vec![("dynamicsGlaze", Value::Bool(true))]), (Some(2.0), Some(0.0)));
        // none of them: as its switches say
        assert_eq!(mode_and_dilution(Vec::new()), (Some(2.0), Some(0.8)));
    }

    #[test]
    fn an_old_file_s_missing_keys_take_the_values_brushes_had_then() {
        let read_with = |fields: Vec<(&str, Value)>| {
            let mut b = Builder::new();
            let root = b.reserve();
            let name = b.string("Old");
            let mut all = vec![("name", name)];
            all.extend(fields);
            b.fill(&root, &["SilicaBrush", "NSObject"], all);
            let mut zip = ZipWriter::new();
            zip.add("Brush.archive", &b.finish(root));
            read(&zip.finish()).unwrap()
        };
        let back = read_with(vec![
            ("dynamicsSmudgeAccumulation", Value::Real(0.2)),
            ("dynamicsPressureSpeed", Value::Real(0.4)),
            ("grainBlendMode", Value::Int(19)),
            ("dualBlendMode", Value::Int(3)),
        ]);
        let get = |k: &str| back.settings.iter().rev().find(|(key, _)| key == k).map(|(_, v)| *v);
        // none where the file has none, not our own pen's: streamline, size by pressure, taper
        for key in ["streamline", "pressure_size", "pen_taper_start", "touch_taper_size", "spacing_jitter"] {
            assert_eq!(get(key), Some(0.0), "{key}");
        }
        // the grain moving with each stamp, at full depth and offset each stroke; the shape whole
        assert_eq!(get("grain_behavior"), Some(0.0));
        assert_eq!(
            (get("grain_depth"), get("grain_offset_jitter"), get("roundness")),
            (Some(1.0), Some(1.0), Some(1.0))
        );
        // the tilt angle a tenth (each tilt control following it), the flow full
        assert!((get("tilt_angle").unwrap() - 0.1).abs() < 1e-6);
        assert_eq!((get("size_tilt_angle"), get("flow")), (None, Some(1.0)));
        // the wet mix pulls as the smudge does
        assert!((get("wet_pull").unwrap() - 0.2).abs() < 1e-6 && (get("smudge_pull").unwrap() - 0.2).abs() < 1e-6);
        // one response for all four of the pressure's uses
        for key in ["pressure_size_response", "pressure_opacity_response", "pressure_bleed_response"] {
            assert!((get(key).unwrap() - 0.4).abs() < 1e-6, "{key}");
        }
        assert!((get("pressure_roundness_response").unwrap() - 0.4).abs() < 1e-6);
        // Darken as it was numbered, and a second once added on combining normally
        assert_eq!(get("grain_blend"), Some(BlendMode::Darken.id() as f32));
        assert_eq!(get("dual_blend"), Some(BlendMode::Normal.id() as f32));
        // a smudge pull missing too: half, and the wet mix's with it
        let none = read_with(vec![]);
        let get = |k: &str| none.settings.iter().rev().find(|(key, _)| key == k).map(|(_, v)| *v);
        assert_eq!((get("smudge_pull"), get("wet_pull")), (Some(0.5), Some(0.5)));
    }

    #[test]
    fn an_old_file_s_canvas_grain_turns_a_quarter_round_and_isnt_inverted() {
        let read_with = |fields: Vec<(&str, Value)>| {
            let mut b = Builder::new();
            let root = b.reserve();
            let name = b.string("Old");
            let mut all = vec![("name", name), ("textureInverted", Value::Bool(true))];
            all.extend(fields);
            b.fill(&root, &["SilicaBrush", "NSObject"], all);
            let mut zip = ZipWriter::new();
            zip.add("Brush.archive", &b.finish(root));
            zip.add("Grain.png", b"grain");
            let back = read(&zip.finish()).unwrap();
            let turn = back.settings.iter().rev().find(|(key, _)| key == "grain_turn").map_or(0.0, |(_, v)| *v);
            (turn, back.grain)
        };
        let inverted = |yes| Texture::Image { bytes: b"grain".to_vec(), inverted: yes };
        // fixed to the canvas, with only the older key: 1 as 3 (a quarter turn back), 2 as 4,
        // 3 as 2, anything else none; never inverted
        let older = |o| vec![("textureApplication", Value::Int(1)), ("textureOrientation", Value::Int(o))];
        assert_eq!(read_with(older(1)), (-0.5, inverted(false)));
        assert_eq!(read_with(older(2)), (0.5, inverted(false)));
        assert_eq!(read_with(older(3)), (1.0, inverted(false)));
        assert_eq!(read_with(older(4)), (0.0, inverted(false)));
        // moving, or with the newer key (which wins over the older): as it says
        let moving = vec![("textureApplication", Value::Int(0)), ("textureOrientation", Value::Int(3))];
        assert_eq!(read_with(moving), (-0.5, inverted(true)));
        let both = vec![
            ("textureApplication", Value::Int(1)),
            ("textureOrientation", Value::Int(3)),
            ("grainOrientation", Value::Int(2)),
        ];
        assert_eq!(read_with(both), (1.0, inverted(true)));
    }

    #[test]
    fn other_files_are_not_brushes() {
        assert!(read(b"nothing").is_none());
        let mut zip = ZipWriter::new();
        zip.add("something.txt", b"hello");
        assert!(read(&zip.finish()).is_none());
    }

    /// Prints what a brush file holds as the studio's controls:
    /// `BRUSH_FILE=path cargo test -p procraft-engine brush_file_controls -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn brush_file_controls() {
        let Ok(path) = std::env::var("BRUSH_FILE") else { return };
        let bytes = std::fs::read(path).unwrap();
        if let Some((name, brushes)) = read_set(&bytes) {
            println!(
                "set {name}: {}",
                brushes
                    .iter()
                    .map(|b| format!("{} ({:?})", b.name, matches!(b.shape, Texture::Image { .. })))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return;
        }
        let file = read(&bytes).unwrap();
        println!(
            "{} by {:?}; shape {:?}",
            file.name,
            file.author,
            match &file.shape {
                Texture::Image { bytes, .. } => format!("image of {} bytes", bytes.len()),
                t => format!("{t:?}"),
            }
        );
        for (k, v) in &file.settings {
            println!("  {k} = {v:.4}");
        }
    }
    fn plain_pictures<'a>() -> Pictures<'a> {
        Pictures {
            shape_png: b"shape",
            grain_png: None,
            metallic_png: None,
            roughness_png: None,
            thumbnail_png: b"thumb",
            author_png: None,
            signature_png: None,
            secondary: None,
        }
    }

    /// A set of three brushes, in folders BRUSH-0 to BRUSH-2, and their names.
    fn sample_set() -> (Vec<u8>, Vec<String>) {
        let brushes: Vec<Brush> =
            crate::library::library().into_iter().next().unwrap().brushes.into_iter().take(3).collect();
        let list: Vec<(&Brush, &str, Pictures<'_>)> = brushes.iter().map(|b| (b, "", plain_pictures())).collect();
        (write_set("Sample", &list, |i| format!("BRUSH-{i}")), brushes.iter().map(|b| b.name.clone()).collect())
    }

    /// `file`'s entries as `change` leaves them (none: left out), then the `extra` entries.
    fn rezip(file: &[u8], change: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>, extra: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let zip = ZipReader::new(file).unwrap();
        let mut out = ZipWriter::new();
        for name in zip.names().map(str::to_owned).collect::<Vec<_>>() {
            if let Some(data) = change(&name, zip.read(&name).unwrap()) {
                out.add(&name, &data);
            }
        }
        for (name, data) in extra {
            out.add(name, data);
        }
        out.finish()
    }

    fn list_of(name: &str, folders: &[&str]) -> Vec<u8> {
        let mut list = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n<key>brushes</key>\n<array>\n",
        );
        for f in folders {
            list.push_str(&format!("<string>{f}</string>\n"));
        }
        list.push_str(&format!("</array>\n<key>name</key>\n<string>{name}</string>\n</dict>\n</plist>\n"));
        list.into_bytes()
    }

    #[test]
    fn a_set_holds_the_brushes_its_list_names_in_its_order_not_the_copies_kept_in_them() {
        let (file, names) = sample_set();
        let archive = |f: &str| ZipReader::new(&file).unwrap().read(&format!("{f}/Brush.archive")).unwrap();
        // a reset copy (and a reset copy's dual brush) inside the first brush's folder holding
        // another brush's archive, and a folder of the file that the list leaves out
        let file = rezip(
            &file,
            |_, d| Some(d),
            &[
                ("BRUSH-0/Reset/Brush.archive", archive("BRUSH-2")),
                ("BRUSH-0/Reset/Sub01/Brush.archive", archive("BRUSH-2")),
                ("STRAY/Brush.archive", archive("BRUSH-1")),
            ],
        );
        let set = SetFile::open(&file).unwrap();
        assert_eq!(set.name, "Sample");
        assert_eq!(set.folders, ["BRUSH-0", "BRUSH-1", "BRUSH-2"]);
        assert_eq!(set.unlisted, ["STRAY"]);
        let read: Vec<String> = set.folders.iter().map(|f| set.read(f).unwrap().name).collect();
        assert_eq!(read, names);
        // the reset copy made the first brush no other, and no second brush
        assert!(set.read("BRUSH-0").unwrap().secondary.is_none());
        assert_eq!(read_set(&file).unwrap().1.len(), 3);
    }

    #[test]
    fn a_brush_that_cant_be_read_is_told_of_and_the_rest_still_read() {
        let (file, names) = sample_set();
        let file = rezip(
            &file,
            |n, d| match n {
                "BRUSH-1/Brush.archive" => None,
                "BRUSH-2/Brush.archive" => Some(b"not a plist".to_vec()),
                _ => Some(d),
            },
            &[],
        );
        let set = SetFile::open(&file).unwrap();
        assert_eq!(set.folders.len(), 3);
        assert_eq!(set.read("BRUSH-1").unwrap_err(), Failure::Missing);
        assert_eq!(set.read("BRUSH-2").unwrap_err(), Failure::NotABrush);
        assert_eq!(set.read("BRUSH-0").unwrap().name, names[0]);
        assert_eq!(read_set(&file).unwrap().1.len(), 1);
    }

    #[test]
    fn a_folder_name_that_leads_out_of_the_file_is_refused() {
        let (file, _) = sample_set();
        let set = SetFile::open(&file).unwrap();
        for bad in ["", "  ", "..", "../BRUSH-0", "/BRUSH-0", "a/../../b", "BRUSH-0\\x", "BRUSH\u{0}-0", "./BRUSH-0"] {
            assert_eq!(set.read(bad).unwrap_err(), Failure::Name, "{bad:?}");
        }
        assert_eq!(set.read(&"x".repeat(300)).unwrap_err(), Failure::Name);
        assert!(set.read("BRUSH-0").is_ok());
    }

    #[test]
    fn a_folder_the_list_names_twice_is_read_once_and_a_name_the_file_repeats_reads_its_first() {
        let (file, names) = sample_set();
        let archive = |f: &str| ZipReader::new(&file).unwrap().read(&format!("{f}/Brush.archive")).unwrap();
        let file = rezip(
            &file,
            |n, d| Some(if n == "brushset.plist" { list_of("Twice", &["BRUSH-0", "BRUSH-1", "BRUSH-0"]) } else { d }),
            // a second entry of the same name, holding another brush
            &[("BRUSH-0/Brush.archive", archive("BRUSH-2"))],
        );
        let set = SetFile::open(&file).unwrap();
        assert_eq!(set.folders, ["BRUSH-0", "BRUSH-1"]);
        assert_eq!(set.repeated, ["BRUSH-0"]);
        assert_eq!(set.repeated_entries, 1);
        assert_eq!(set.read("BRUSH-0").unwrap().name, names[0]);
    }

    #[test]
    fn a_name_repeated_with_the_same_contents_is_no_conflict_one_with_other_contents_is() {
        let (file, names) = sample_set();
        let archive = |f: &str| ZipReader::new(&file).unwrap().read(&format!("{f}/Brush.archive")).unwrap();
        // Procreate writes its empty `.empty` markers twice; an entry written twice alike is the same file
        let alike = rezip(
            &file,
            |_, d| Some(d),
            &[
                ("BRUSH-0/.empty", vec![]),
                ("BRUSH-0/.empty", vec![]),
                ("BRUSH-1/.empty", vec![]),
                ("BRUSH-1/.empty", vec![]),
                ("BRUSH-1/Brush.archive", archive("BRUSH-1")),
            ],
        );
        let set = SetFile::open(&alike).unwrap();
        assert_eq!(set.repeated_entries, 0);
        assert_eq!(ZipReader::new(&alike).unwrap().repeated_names(), 3);
        assert_eq!(set.read("BRUSH-1").unwrap().name, names[1]);
        // a repeat holding something else is told of, and the first is still the one read
        let other = rezip(
            &alike,
            |_, d| Some(d),
            &[("BRUSH-1/Brush.archive", archive("BRUSH-2")), ("BRUSH-0/.empty", b"not empty".to_vec())],
        );
        let set = SetFile::open(&other).unwrap();
        assert_eq!(set.repeated_entries, 2);
        assert_eq!(set.read("BRUSH-1").unwrap().name, names[1]);
    }

    #[test]
    fn an_archive_or_an_image_past_the_limits_is_refused_not_unpacked() {
        let (file, names) = sample_set();
        let archive_too_big =
            rezip(&file, |n, d| Some(if n == "BRUSH-1/Brush.archive" { vec![0; MOST_ARCHIVE + 1] } else { d }), &[]);
        let set = SetFile::open(&archive_too_big).unwrap();
        assert_eq!(set.read("BRUSH-1").unwrap_err(), Failure::TooLarge);
        assert_eq!(set.read("BRUSH-0").unwrap().name, names[0]);

        // an image of the brush's own that is too large is left out, and said to be
        let image_too_big =
            rezip(&file, |n, d| Some(if n == "BRUSH-0/Shape.png" { vec![0; MOST_IMAGE + 1] } else { d }), &[]);
        let read = SetFile::open(&image_too_big).unwrap().read("BRUSH-0").unwrap();
        assert_eq!(read.shape, Texture::None);
        assert_eq!(read.problems, [Problem::Image(Role::Shape, Failure::TooLarge)]);
        // the same image within the limits reads
        let fine = SetFile::open(&file).unwrap().read("BRUSH-0").unwrap();
        assert!(matches!(fine.shape, Texture::Image { .. }));
        assert!(fine.problems.is_empty());
    }

    #[test]
    fn a_damaged_entry_is_told_of_not_passed_over() {
        let (file, _) = sample_set();
        // a stored entry's bytes cut short: the directory says more than the file holds
        let mut cut = file.clone();
        let at = cut.windows(5).position(|w| w == b"shape").unwrap();
        cut.truncate(at);
        assert!(SetFile::open(&cut).is_none() || read_set(&cut).is_none_or(|(_, b)| b.len() < 3));
    }

    #[test]
    fn a_dual_brush_that_wont_read_is_told_of() {
        let (file, _) = sample_set();
        let file = rezip(&file, |_, d| Some(d), &[("BRUSH-0/Sub01/Brush.archive", b"junk".to_vec())]);
        let set = SetFile::open(&file).unwrap();
        let read = set.read("BRUSH-0").unwrap();
        assert!(read.secondary.is_none());
        assert_eq!(read.problems, [Problem::Second(Failure::NotABrush)]);
        // a brush with no folder for a second has nothing to tell
        assert!(set.read("BRUSH-1").unwrap().problems.is_empty());
    }

    #[test]
    fn a_dual_brush_that_reads_comes_with_its_brush() {
        let mut brush = Brush::round_pen();
        brush.secondary = Some(Box::new(Brush { name: "Second".into(), ..Brush::round_pen() }));
        let pictures = Pictures { secondary: Some(Box::new(plain_pictures())), ..plain_pictures() };
        let file = write_set("Dual", &[(&brush, "", pictures)], |i| format!("B{i}"));
        let set = SetFile::open(&file).unwrap();
        let read = set.read("B0").unwrap();
        assert_eq!(read.secondary.as_ref().map(|s| s.name.as_str()), Some("Second"));
        assert!(read.problems.is_empty());
        // its folder holds the second's files: it is no brush of the set
        assert_eq!(set.folders, ["B0"]);
        assert!(set.unlisted.is_empty());
    }

    /// `file`'s brush `BRUSH-0` with `add` run on its archive's objects and root fields.
    fn with_added_settings(file: &[u8], add: impl FnOnce(&mut Vec<Value>, &mut Vec<(String, Value)>)) -> Vec<u8> {
        let archive = ZipReader::new(file).unwrap().read("BRUSH-0/Brush.archive").unwrap();
        let mut value = plist::read(&archive).unwrap();
        let Value::Dict(top) = &mut value else { panic!("a dictionary") };
        let root = top.iter().find(|(k, _)| k == "$top").and_then(|(_, v)| v.get("root")?.as_uid()).unwrap();
        let (_, Value::Array(objects)) = top.iter_mut().find(|(k, _)| k == "$objects").unwrap() else {
            panic!("objects")
        };
        let mut fields = match objects.get(root as usize) {
            Some(Value::Dict(fields)) => fields.clone(),
            _ => panic!("the root"),
        };
        add(objects, &mut fields);
        objects[root as usize] = Value::Dict(fields);
        rezip(file, |n, d| Some(if n == "BRUSH-0/Brush.archive" { plist::write(&value) } else { d }), &[])
    }

    /// An archived object of `classes` (itself first) with `fields`, its reference.
    fn archived(objects: &mut Vec<Value>, classes: &[&str], mut fields: Vec<(&str, Value)>) -> Value {
        objects.push(Value::Dict(vec![
            ("$classes".to_owned(), Value::Array(classes.iter().map(|c| Value::String((*c).to_owned())).collect())),
            ("$classname".to_owned(), Value::String(classes[0].to_owned())),
        ]));
        let class = Value::Uid(objects.len() as u64 - 1);
        fields.push(("$class", class));
        objects.push(Value::Dict(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()));
        Value::Uid(objects.len() as u64 - 1)
    }

    #[test]
    fn what_a_file_holds_that_nothing_reads_is_kept_and_written_out_again() {
        let (file, _) = sample_set();
        // what we write is all read back
        let clean = read_in(&ZipReader::new(&file).unwrap(), "BRUSH-0/").unwrap();
        assert_eq!((clean.unread, clean.carried), (Vec::<String>::new(), Vec::new()));
        // settings some other version of the app keeps: a number, a switch, a count, a text, a "nothing",
        // and an object of plain fields (the kind of a barrel roll's response)
        let changed = with_added_settings(&file, |objects, fields| {
            fields.push(("futureSetting".to_owned(), Value::Real(0.5)));
            fields.push(("futureSwitch".to_owned(), Value::Bool(true)));
            fields.push(("futureCount".to_owned(), Value::Int(-7)));
            objects.push(Value::String("a note".to_owned()));
            fields.push(("futureNote".to_owned(), Value::Uid(objects.len() as u64 - 1)));
            fields.push(("futureNothing".to_owned(), Value::Uid(0)));
            let roll = archived(
                objects,
                &["ValkyrieBrushRollParameters", "NSObject"],
                vec![
                    ("mode", Value::Int(1)),
                    ("activationOrigin", Value::Real(3.5)),
                    ("activationRange", Value::Real(0.25)),
                    ("activationFalloff", Value::Real(1.5)),
                ],
            );
            fields.push(("futureRollParameters".to_owned(), roll));
            // (one the reader has a place for is not carried, whether or not anything draws by it)
            fields.push(("dynamicsRollSize".to_owned(), Value::Real(0.25)));
        });
        let first = SetFile::open(&changed).unwrap().read("BRUSH-0").unwrap();
        assert!(first.unread.is_empty(), "lost: {:?}", first.unread);
        let roll = Carried::Object {
            classes: vec!["ValkyrieBrushRollParameters".into(), "NSObject".into()],
            fields: vec![
                ("activationFalloff".into(), Carried::Real(1.5)),
                ("activationOrigin".into(), Carried::Real(3.5)),
                ("activationRange".into(), Carried::Real(0.25)),
                ("mode".into(), Carried::Int(1)),
            ],
        };
        let mut got = first.carried.clone();
        // (an object's fields in the order the archive keeps them)
        if let Some((_, Carried::Object { fields, .. })) = got.iter_mut().find(|(k, _)| k == "futureRollParameters") {
            fields.sort_by(|a, b| a.0.cmp(&b.0));
        }
        let keys: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            ["futureCount", "futureNote", "futureNothing", "futureRollParameters", "futureSetting", "futureSwitch"]
        );
        assert_eq!(got[0].1, Carried::Int(-7));
        assert_eq!(got[1].1, Carried::Text("a note".into()));
        assert_eq!(got[2].1, Carried::Null);
        assert_eq!(got[3].1, roll);
        assert_eq!(got[4].1, Carried::Real(0.5));
        assert_eq!(got[5].1, Carried::Bool(true));
        // a brush that holds them writes them out again, and the file read once more holds the same
        let brush = Brush { carried: first.carried.clone(), ..Brush::round_pen() };
        let again = read_in(&ZipReader::new(&write(&brush, "", &plain_pictures())).unwrap(), "").unwrap();
        assert!(again.unread.is_empty(), "lost: {:?}", again.unread);
        assert_eq!(again.carried, first.carried);
        // a key this app writes itself keeps this app's value, not a carried one
        let clash =
            Brush { carried: vec![("name".into(), Carried::Text("not the name".into()))], ..Brush::round_pen() };
        let named = super::read(&write(&clash, "", &plain_pictures())).unwrap();
        assert_eq!(named.name, clash.name);
    }

    #[test]
    fn settings_that_cant_be_kept_are_listed_as_lost() {
        let (file, _) = sample_set();
        let changed = with_added_settings(&file, |objects, fields| {
            // a list, an object holding an object, a text too long, a number that is not one
            let list =
                archived(objects, &["NSArray", "NSObject"], vec![("NS.objects", Value::Array(vec![Value::Real(1.0)]))]);
            fields.push(("aList".to_owned(), list));
            let inner = archived(objects, &["Inner", "NSObject"], vec![("v", Value::Int(1))]);
            let outer = archived(objects, &["Outer", "NSObject"], vec![("inner", inner)]);
            fields.push(("anObjectInAnObject".to_owned(), outer));
            objects.push(Value::String("x".repeat(Carried::MOST_TEXT + 1)));
            fields.push(("aLongText".to_owned(), Value::Uid(objects.len() as u64 - 1)));
            fields.push(("notANumber".to_owned(), Value::Real(f64::NAN)));
            fields.push(("fine".to_owned(), Value::Int(3)));
        });
        let read = SetFile::open(&changed).unwrap().read("BRUSH-0").unwrap();
        assert_eq!(read.unread, ["aList", "aLongText", "anObjectInAnObject", "notANumber"]);
        assert_eq!(read.carried, [("fine".to_owned(), Carried::Int(3))]);
    }

    #[test]
    fn no_more_settings_are_kept_than_the_limit_and_the_rest_are_listed_as_lost() {
        let (file, _) = sample_set();
        let most = Carried::MOST_SETTINGS;
        let changed = with_added_settings(&file, |_, fields| {
            for i in 0..most + 5 {
                fields.push((format!("setting{i:03}"), Value::Int(i as i64)));
            }
        });
        let read = SetFile::open(&changed).unwrap().read("BRUSH-0").unwrap();
        assert_eq!((read.carried.len(), read.unread.len()), (most, 5));
        assert_eq!(read.unread.first().map(String::as_str), Some(format!("setting{most:03}").as_str()));
    }

    #[test]
    fn a_stock_picture_the_file_doesnt_hold_reads_as_its_name() {
        let mut brush = Brush::round_pen();
        brush.stock.shape = Some(crate::brush::StockImage::named("Procreate_Library/Kombu_Shape.png", true));
        brush.stock.grain = Some(crate::brush::StockImage::named("Brush-Preset-Blank.png", false));
        let file = write_set("Stock", &[(&brush, "", plain_pictures())], |i| format!("B{i}"));
        let read = SetFile::open(&file).unwrap().read("B0").unwrap();
        assert_eq!(read.shape, Texture::Stock { name: "Procreate_Library/Kombu_Shape.png".into(), inverted: true });
        assert_eq!(read.grain, Texture::Stock { name: "Brush-Preset-Blank.png".into(), inverted: false });
        assert!(read.problems.is_empty());
    }

    #[test]
    fn an_xml_list_and_a_binary_one_both_read() {
        let (file, _) = sample_set();
        let xml = SetFile::open(&file).unwrap().folders;
        // the same list as a binary property list
        let list = Value::Dict(vec![
            ("name".to_owned(), Value::String("Binary".to_owned())),
            ("brushes".to_owned(), Value::Array(xml.iter().map(|f| Value::String(f.clone())).collect())),
        ]);
        let binary = rezip(&file, |n, d| Some(if n == "brushset.plist" { plist::write(&list) } else { d }), &[]);
        let set = SetFile::open(&binary).unwrap();
        assert_eq!((set.name.as_str(), set.folders.len()), ("Binary", 3));
    }

    #[test]
    fn a_size_past_what_the_controls_reach_is_kept_to_their_end() {
        let mut b = Brush::round_pen();
        // closely spaced: it may be smaller than a roomy brush
        b.spacing = Brush::spacing_within_reach(0.01);
        set_sizes(&mut b, 1e6, Some(0.5));
        let most = b.most_size() * b.size_unit();
        assert!((b.max_size - most).abs() < 1e-3, "{} {most}", b.max_size);
        // kept as its control's place and read back, as after a restart: the same
        let mut again = b.clone();
        again.set_setting("max_size", b.setting("max_size"));
        assert!((again.max_size - b.max_size).abs() < 1e-3 * b.max_size);
    }

    /// A stroke across 700 px, wiggling, that a finger lays (pressure, tilt and the rest as a
    /// touch screen gives them: full and none) or a pen does (all of them changing).
    fn trace(pen: bool, samples: usize) -> Vec<crate::input::Sample> {
        (0..=samples)
            .map(|i| {
                let t = i as f32 / samples as f32;
                let at = Vec2::new(40.0 + 700.0 * t, 200.0 + 80.0 * (t * 9.0).sin());
                let mut s = crate::input::Sample::at(
                    at,
                    if pen { 0.05 + 0.95 * t } else { 1.0 },
                    i as f64 * 150.0 / samples as f64,
                );
                if pen {
                    s.tilt = 1.3 * t;
                    s.azimuth = 6.0 * t;
                    s.roll = 3.0 * t;
                }
                s
            })
            .collect()
    }

    /// Whether anything a stamp holds is not a number (a stamp shows as text, its numbers as they
    /// are: "NaN", "inf" or "-inf" among them).
    fn has_no_number(stamp: &crate::stroke::Stamp) -> bool {
        format!("{stamp:?}")
            .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '.'))
            .any(|t| matches!(t, "NaN" | "inf" | "-inf"))
    }

    #[test]
    fn the_check_for_a_stamp_that_is_not_a_number_sees_one() {
        use crate::stroke::Stamp;
        let round = |radius: f32, alpha: f32| Stamp::round(Vec2::new(1.0, 2.0), radius, alpha);
        assert!(!has_no_number(&round(5.0, 0.5)));
        assert!(has_no_number(&round(f32::NAN, 0.5)));
        assert!(has_no_number(&round(5.0, f32::INFINITY)));
        assert!(has_no_number(&round(f32::NEG_INFINITY, 0.5)));
        assert!(has_no_number(&Stamp::round(Vec2::new(f32::NAN, 2.0), 5.0, 0.5)));
    }

    /// Every setting the files keep, with the numbers a file can hold at and past its ends (and a
    /// damaged one's): a brush made of it draws finite stamps, and a bounded number of them, under a
    /// finger or a pen, small or big, over a short stroke or a long one. Zero spacing among them.
    #[test]
    fn every_setting_at_and_past_its_ends_draws_finite_stamps_in_bounded_number() {
        use crate::input::Pointer;
        use crate::stroke::StrokeBuilder;
        // the most stamps a stroke of this length may make: a stamp every quarter pixel (the least
        // gap) as many times over as a stamp may be counted
        let length = 760.0_f32;
        let most = (length / 0.25) as usize * crate::studio::MAX_COUNT as usize;
        let mut fattest = (0, String::new());
        for &(control, key, kept) in PLAIN {
            for file_value in [-1.0e9, -1.0, 0.0, 0.5, 1.0, 2.0, 100.0, 1.0e9, f64::NAN, f64::INFINITY] {
                let mut brush = Brush::round_pen();
                brush.set_setting(control, to_control(kept, file_value));
                for (pen, samples, diameter) in
                    [(false, 60, 40.0), (true, 60, 4.0), (false, 700, 400.0), (true, 8, 2000.0)]
                {
                    let mut builder = StrokeBuilder::new(
                        brush.clone(),
                        diameter,
                        if pen { Pointer::Stylus } else { Pointer::Finger },
                    );
                    let mut stamps = builder.add(&trace(pen, samples));
                    stamps.extend(builder.finish());
                    let what = format!(
                        "{control} ({key}) = {file_value} in the file, {} with {samples} samples, {diameter} px",
                        if pen { "a pen" } else { "a finger" }
                    );
                    assert!(stamps.len() <= most, "{} stamps: {what}", stamps.len());
                    if stamps.len() > fattest.0 {
                        fattest = (stamps.len(), what.clone());
                    }
                    if let Some(bad) = stamps.iter().find(|s| has_no_number(s)) {
                        panic!("{what}: a stamp that is not a number: {bad:?}");
                    }
                }
            }
        }
        eprintln!("most stamps in a stroke of {length} px: {} ({})", fattest.0, fattest.1);
    }

    /// A brush of one archive, its name and `fields` the only keys it holds.
    fn read_fields(fields: Vec<(&str, Value)>) -> BrushFile {
        let mut b = Builder::new();
        let root = b.reserve();
        let name = b.string("Fixture");
        let mut all = vec![("name", name)];
        all.extend(fields);
        b.fill(&root, &["SilicaBrush", "NSObject"], all);
        let mut zip = ZipWriter::new();
        zip.add("Brush.archive", &b.finish(root));
        read(&zip.finish()).unwrap()
    }

    /// The last value a file's controls give `key`.
    fn control_of(file: &BrushFile, key: &str) -> Option<f32> {
        file.settings.iter().rev().find(|(k, _)| k == key).map(|(_, v)| *v)
    }

    #[test]
    fn a_combined_brush_comes_with_its_second_brush_and_the_way_the_two_combine() {
        // the ways of combining that a real set's five combined brushes use: Normal, Linear Burn,
        // Color Dodge and Darken (each written, read again with both brushes)
        for mode in [BlendMode::Normal, BlendMode::LinearBurn, BlendMode::ColorDodge, BlendMode::Darken] {
            let mut second = Brush::round_pen();
            second.set_setting("roundness", 0.5);
            let mut brush = Brush::round_pen();
            brush.secondary = Some(Box::new(second));
            brush.set_setting("dual_blend", mode.id() as f32);
            let pictures = Pictures { secondary: Some(Box::new(plain_pictures())), ..plain_pictures() };
            let back = read(&write(&brush, "", &pictures)).unwrap();
            let second = back.secondary.as_deref().unwrap_or_else(|| panic!("{mode:?}: no second brush"));
            // the second is read as the brush it is (its own settings), and the main's way of
            // combining is what the file named
            assert_eq!(control_of(second, "roundness"), Some(0.5), "{mode:?}");
            assert_eq!(control_of(&back, "dual_blend"), Some(mode.id() as f32), "{mode:?}");
            // as a brush, with the second set to combine so
            let mut made = Brush::round_pen();
            made.set_settings(back.settings.iter().map(|(k, v)| (k.as_str(), *v)));
            assert_eq!(made.setting("dual_blend"), mode.id() as f32, "{mode:?}");
        }
    }

    #[test]
    fn the_newer_blend_number_decides_how_a_second_combines_and_the_older_stands_alone() {
        let dual = |fields: Vec<(&str, Value)>| control_of(&read_fields(fields), "dual_blend");
        let id = |m: BlendMode| Some(m.id() as f32);
        let number = |m: BlendMode| Value::Int(crate::native::blend_to(m));
        // the newer key alone; the older alone (Darken is 19 there and 34 in the newer; Add, which
        // a second no longer combines by, reads as Normal)
        assert_eq!(dual(vec![("dualBlendModeExtended", Value::Int(DARKEN))]), id(BlendMode::Darken));
        assert_eq!(dual(vec![("dualBlendMode", Value::Int(OLD_DARKEN))]), id(BlendMode::Darken));
        assert_eq!(dual(vec![("dualBlendMode", Value::Int(OLD_ADD))]), id(BlendMode::Normal));
        assert_eq!(dual(vec![("dualBlendModeExtended", number(BlendMode::LinearBurn))]), id(BlendMode::LinearBurn));
        assert_eq!(dual(vec![("dualBlendModeExtended", number(BlendMode::ColorDodge))]), id(BlendMode::ColorDodge));
        // both, the older saying Darken and the newer Color Dodge: the newer's
        assert_eq!(
            dual(vec![
                ("dualBlendMode", Value::Int(OLD_DARKEN)),
                ("dualBlendModeExtended", number(BlendMode::ColorDodge))
            ]),
            id(BlendMode::ColorDodge)
        );
        // neither: no word on it, so the brush combines as a new one does (normally)
        assert_eq!(dual(vec![]), None);
        let mut made = Brush::round_pen();
        made.set_settings(read_fields(vec![]).settings.iter().map(|(k, v)| (k.as_str(), *v)));
        assert_eq!(made.setting("dual_blend"), BlendMode::Normal.id() as f32);
    }

    #[test]
    fn a_blend_number_no_mode_has_is_told_of_as_lost_and_the_known_ones_are_not() {
        let lost = |fields: Vec<(&str, Value)>| read_fields(fields).unread;
        // none of these is told of: a layer's mode, behind, the older Darken and Add (a second's), the
        // grain's own modes
        for fields in [
            vec![("extendedBlend2", Value::Int(9))],
            vec![("blendMode", Value::Int(BEHIND_NUMBER))],
            vec![("burntEdgesBlendMode", Value::Int(1))],
            vec![("dualBlendMode", Value::Int(OLD_ADD))],
            vec![("dualBlendMode", Value::Int(OLD_DARKEN))],
            vec![("grainBlendModeExtended", Value::Int(i64::from(GRAIN_HEIGHT)))],
            vec![("dualBlendModeExtended", Value::Int(i64::from(GRAIN_LINEAR_HEIGHT)))],
        ] {
            assert_eq!(lost(fields.clone()), Vec::<String>::new(), "{fields:?}");
        }
        // one no mode has is: it reads as Normal, and the file's number is in what is said
        let told = lost(vec![("extendedBlend2", Value::Int(77)), ("dualBlendMode", Value::Int(76))]);
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told.iter().any(|t| t.starts_with("extendedBlend2=77 ")), "{told:?}");
        assert!(told.iter().any(|t| t.starts_with("dualBlendMode=76 ")), "{told:?}");
        let file = read_fields(vec![("extendedBlend2", Value::Int(77))]);
        assert_eq!(control_of(&file, "blend_mode"), Some(BlendMode::Normal.id() as f32));
        // only the key the reader goes by counts: an older key under a newer that is known is no loss
        assert!(lost(vec![("extendedBlend2", Value::Int(9)), ("blendMode", Value::Int(77))]).is_empty());
    }

    #[test]
    fn a_zero_spacing_is_a_valid_one_it_draws_a_bounded_run_of_stamps() {
        use crate::input::Pointer;
        use crate::stroke::StrokeBuilder;
        let file = read_fields(vec![("plotSpacing", Value::Real(0.0)), ("plotSpacingVersion", Value::Int(1))]);
        // read as the least spacing there is, not left out and not taken for a missing key
        assert_eq!(control_of(&file, "spacing"), Some(0.0));
        let mut brush = Brush::round_pen();
        brush.set_settings(file.settings.iter().map(|(k, v)| (k.as_str(), *v)));
        assert_eq!(brush.setting("spacing"), 0.0);
        // drawn: stamps (a stroke is not empty) and not endless ones, finite, under a finger or a pen
        let most = (760.0_f32 / 0.25) as usize * crate::studio::MAX_COUNT as usize;
        for (pen, samples, diameter) in [(false, 60, 40.0), (true, 60, 4.0), (false, 700, 400.0), (true, 8, 2000.0)] {
            let mut builder =
                StrokeBuilder::new(brush.clone(), diameter, if pen { Pointer::Stylus } else { Pointer::Finger });
            let mut stamps = builder.add(&trace(pen, samples));
            stamps.extend(builder.finish());
            let what = format!("{} with {samples} samples at {diameter} px", if pen { "a pen" } else { "a finger" });
            assert!(!stamps.is_empty(), "no stamps: {what}");
            assert!(stamps.len() <= most, "{} stamps: {what}", stamps.len());
            assert!(stamps.iter().all(|s| !has_no_number(s)), "{what}");
        }
    }

    #[test]
    fn a_number_past_the_end_of_its_control_is_told_of_and_the_ends_themselves_are_not() {
        // jitter: the file's number is 3 x the control^2.2, so a control of 2 (200%) is 13.78 in the file
        // and the control's end (1.73) is 10
        let held = held_at_the_end("jitter_lateral", 2.0).expect("past the end");
        assert_eq!(held.key, "plotJitter");
        assert!((held.file - 3.0 * 2f64.powf(2.2)).abs() < 1e-3, "{held:?}");
        assert!((held.held - f64::from(crate::stroke::JITTER_FILE_MOST)).abs() < 1e-3, "{held:?}");
        // the studio's slider end (1) is held no more
        assert!(held_at_the_end("jitter_lateral", 1.0).is_none());
        assert!(held_at_the_end("jitter_lateral", 0.0).is_none());
        // a choice, and a control no file has, have no end of this kind
        assert!(held_at_the_end("blend_mode", 99.0).is_none());
        assert!(held_at_the_end("no such control", 99.0).is_none());
        // for every control: its two ends, and every number between, are never told of; one past
        // either end is told of with the end it is held at
        let mut past = 0;
        for &(control, key, kept) in PLAIN {
            if matches!(kept, Kept::Whole | Kept::Switch | Kept::LastTwoSwapped) {
                continue;
            }
            let Some((least, most)) = control_range(control) else { continue };
            for k in 0..=10 {
                let at = least + (most - least) * k as f32 / 10.0;
                assert!(held_at_the_end(control, at).is_none(), "{control} ({key}) at {at} of {least}..{most}");
            }
            let width = most - least;
            for (value, end) in [(most + 0.5 * width, most), (least - 0.5 * width, least)] {
                let held = held_at_the_end(control, value)
                    .unwrap_or_else(|| panic!("{control} at {value} of {least}..{most}"));
                assert_eq!(held.key, key);
                assert!(
                    (held.held - number_of(to_file(kept, end))).abs() < 1e-3 * held.held.abs().max(1.0),
                    "{control}: {held:?}"
                );
                past += 1;
            }
        }
        // (a good many controls have an end, so the loop was no empty one)
        assert!(past > 100, "{past}");
    }

    #[test]
    fn a_brush_file_holds_where_its_sliders_stand_for_cloning_once_they_were_set() {
        use crate::brush::Notches;
        let at = Notches::CLONE_SLIDERS;
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        // a brush never cloned with: its file has no clone keys, and none are read or carried
        let (file, _) = sample_set();
        let plain = read_in(&ZipReader::new(&file).unwrap(), "BRUSH-0/").unwrap();
        assert_eq!(plain.sliders[at], None);
        assert!(plain.carried.iter().all(|(k, _)| !k.starts_with("clone")), "{:?}", plain.carried);
        // a file that has them (Procreate's newer brushes do): read as the sliders' places, so not carried
        let with = with_added_settings(&file, |_, fields| {
            fields.push(("cloneSize".to_owned(), Value::Real(0.25)));
            fields.push(("cloneOpacity".to_owned(), Value::Real(0.75)));
        });
        let read_with = read_in(&ZipReader::new(&with).unwrap(), "BRUSH-0/").unwrap();
        let [place, opacity] = read_with.sliders[at].expect("cloning's sliders");
        assert!(near(place.powf(SIZE_CURVE), 0.25) && near(opacity, 0.75), "{place} {opacity}");
        assert!(read_with.carried.iter().all(|(k, _)| !k.starts_with("clone")), "{:?}", read_with.carried);
        assert!(read_with.unread.is_empty(), "{:?}", read_with.unread);
        // a brush holding them writes them out, and they read back where they were
        let brush = Brush { sliders: read_with.sliders, ..Brush::round_pen() };
        let back = read_in(&ZipReader::new(&write(&brush, "", &plain_pictures())).unwrap(), "").unwrap();
        let [place_back, opacity_back] = back.sliders[at].expect("written out");
        assert!(near(place_back, place) && near(opacity_back, opacity), "{place_back} {opacity_back}");
        // one never set writes none (no start made up), while painting's, smudging's and erasing's always are
        let none = read_in(&ZipReader::new(&write(&Brush::round_pen(), "", &plain_pictures())).unwrap(), "").unwrap();
        assert_eq!(none.sliders[at], None);
        assert!(none.sliders[..at].iter().all(Option::is_some));
    }

    #[test]
    fn a_jitter_past_the_sliders_end_is_kept_whole_up_to_what_the_controls_hold() {
        let file_of = |c: f32| 3.0 * c.powf(2.2);
        let get = |f: &BrushFile, k: &str| f.settings.iter().rev().find(|(key, _)| key == k).map(|(_, v)| *v);
        let (file, _) = sample_set();
        // Procreate Pocket's Glimmer asks for 7.929 in both, where the studio's slider ends at 3
        let with = with_added_settings(&file, |_, fields| {
            fields.retain(|(k, _)| k != "plotJitter" && k != "plotJitterLongitudinal");
            fields.push(("plotJitter".to_owned(), Value::Real(7.929)));
            fields.push(("plotJitterLongitudinal".to_owned(), Value::Real(7.929)));
        });
        let read_with = read_in(&ZipReader::new(&with).unwrap(), "BRUSH-0/").unwrap();
        let control = get(&read_with, "jitter_lateral").expect("the lateral jitter");
        assert!(control > 1.0 && (file_of(control) - 7.929).abs() < 1e-2, "{control}");
        // the brush made of it holds that, where it was held at the slider's end (1) before
        let mut brush = Brush::round_pen();
        brush.set_settings(read_with.settings.iter().map(|(k, v)| (k.as_str(), *v)));
        for key in ["jitter_lateral", "jitter_linear"] {
            assert!((file_of(brush.setting(key)) - 7.929).abs() < 1e-2, "{key} {}", brush.setting(key));
            assert!(held_at_the_end(key, brush.setting(key)).is_none(), "{key}");
        }
        // written out, it is the file's number again
        let back = read_in(&ZipReader::new(&write(&brush, "", &plain_pictures())).unwrap(), "").unwrap();
        for key in ["jitter_lateral", "jitter_linear"] {
            let c = get(&back, key).expect("written out");
            assert!((file_of(c) - 7.929).abs() < 1e-2, "{key} {c}");
        }
        // what the controls do not hold is held at their end (the file's 10), and told of
        let mut past = Brush::round_pen();
        past.set_setting("jitter_lateral", 3.0);
        assert!((file_of(past.setting("jitter_lateral")) - crate::stroke::JITTER_FILE_MOST).abs() < 1e-2);
        let held = held_at_the_end("jitter_lateral", 3.0).expect("past the end");
        assert!((held.held - 10.0).abs() < 1e-3 && held.file > 30.0, "{held:?}");
    }

    /// The number a file value holds.
    fn number_of(v: Value) -> f64 {
        match v {
            Value::Real(r) => r,
            Value::Int(i) => i as f64,
            Value::Bool(b) => f64::from(u8::from(b)),
            _ => f64::NAN,
        }
    }
}
