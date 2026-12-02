#![allow(clippy::expect_used, clippy::unwrap_used, clippy::indexing_slicing)]
//! The Procreate compatibility document (`docs/procreate-compatibility.md`) held against the code.
//!
//! Every setting the importer reads one to one with a control is a row of the document's measured
//! table, with what drawing shows of it: under a finger, under a pen (as the S Pen gives it:
//! pressure, lean and direction, no barrel roll), under a pen that does give its barrel roll, and in
//! the stroke's style as the renderer is handed it. These tests do the drawing (as `StrokeBuilder`
//! and `StrokeStyle::for_brush` do it for the canvas), so the table can't say a setting does what it
//! doesn't, and can't drift from the code unseen: a setting added to the reader, or one whose effect
//! changed, fails here until the document says so.
//!
//! To rewrite the document's measured tables after a change:
//!
//! ```text
//! PROCRAFT_COMPAT_PROBE_OUT=/tmp/probe.json \
//!   cargo test -p procraft-core --test procreate_compat writes_the_probe
//! python3 scripts/gen_procreate_compat.py /tmp/probe.json
//! ```
//!
//! What this does NOT show: how a stroke LOOKS next to Procreate's (there is no Procreate here to
//! draw a reference); that a setting that changes nothing in the probe changes nothing anywhere (it
//! may act only alongside settings the probe's baselines don't have on, or in the renderer's
//! shaders, or not at all: the document says "none seen", and "not individually verified"); or
//! anything about a phone.

use procraft_engine::brush::Brush;
use procraft_engine::brushfile::{PRESSURE_CURVES, PlainSetting, control_range, plain_settings};
use procraft_engine::input::{Pointer, Sample};
use procraft_engine::stroke::{Stamp, StrokeBuilder};
use procraft_gpu::{StrokeStyle, StrokeTool};

const DOC: &str = include_str!("../../../docs/procreate-compatibility.md");

/// A stroke across 700 px, 60 samples, of one of the three kinds of input.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Input {
    Finger,
    /// A pen as the S Pen is read here: pressure, lean and direction; no barrel roll (0).
    Pen,
    /// A pen that also gives its barrel roll.
    PenWithRoll,
}

fn trace(input: Input) -> Vec<Sample> {
    (0..=60)
        .map(|i| {
            let t = i as f32 / 60.0;
            let at = procraft_engine::geom::Vec2::new(40.0 + 700.0 * t, 200.0 + 80.0 * (t * 9.0).sin());
            let pen = input != Input::Finger;
            let mut s = Sample::at(at, if pen { 0.05 + 0.95 * t } else { 1.0 }, i as f64 * 2.5);
            if pen {
                s.tilt = 1.3 * t;
                s.azimuth = 6.0 * t;
            }
            if input == Input::PenWithRoll {
                s.roll = 3.0 * t;
            }
            s
        })
        .collect()
}

fn stamps(brush: &Brush, input: Input) -> Vec<Stamp> {
    let pointer = if input == Input::Finger { Pointer::Finger } else { Pointer::Stylus };
    let mut builder = StrokeBuilder::new(brush.clone(), 40.0, pointer);
    let mut out = builder.add(&trace(input));
    out.extend(builder.finish());
    out
}

fn style(brush: &Brush) -> StrokeStyle {
    StrokeStyle::for_brush(brush, StrokeTool::Paint, [0.2, 0.4, 0.6], 0.8, false)
}

/// What drawing gave with one brush.
struct Seen {
    finger: Vec<Stamp>,
    pen: Vec<Stamp>,
    roll: Vec<Stamp>,
    style: StrokeStyle,
}

fn seen(brush: &Brush) -> Seen {
    Seen {
        finger: stamps(brush, Input::Finger),
        pen: stamps(brush, Input::Pen),
        roll: stamps(brush, Input::PenWithRoll),
        style: style(brush),
    }
}

/// The brushes a setting is tried on: a plain pen; every continuous setting a third of the way
/// along its range with the choices and switches at their first; and the same with them at their
/// last. (A setting that works only with others on shows its effect on at least one of them.)
fn baselines(settings: &[PlainSetting]) -> Vec<Brush> {
    let mut all = vec![Brush::round_pen()];
    for switches_on in [false, true] {
        let mut brush = Brush::round_pen();
        for s in settings {
            let Some((least, most)) = control_range(s.control) else { continue };
            let v = match (s.choice, switches_on) {
                (true, false) => least,
                (true, true) => most,
                (false, _) => least + 0.35 * (most - least),
            };
            brush.set_setting(s.control, v);
        }
        all.push(brush);
    }
    all
}

struct Row {
    setting: PlainSetting,
    range: Option<(f32, f32)>,
    finger: bool,
    pen: bool,
    roll: bool,
    style: bool,
}

fn probe(settings: &[PlainSetting]) -> Vec<Row> {
    let bases = baselines(settings);
    settings
        .iter()
        .map(|s| {
            let range = control_range(s.control);
            let (least, most) = range.unwrap_or((0.0, 1.0));
            let (mut finger, mut pen, mut roll, mut style) = (false, false, false, false);
            for base in &bases {
                let outcomes: Vec<Seen> = (0..=4)
                    .map(|k| {
                        let mut brush = base.clone();
                        brush.set_setting(s.control, least + (most - least) * k as f32 / 4.0);
                        seen(&brush)
                    })
                    .collect();
                let first = &outcomes[0];
                finger |= outcomes.iter().any(|o| o.finger != first.finger);
                pen |= outcomes.iter().any(|o| o.pen != first.pen);
                roll |= outcomes.iter().any(|o| o.roll != first.roll);
                style |= outcomes.iter().any(|o| o.style != first.style);
            }
            Row { setting: s.clone(), range, finger, pen, roll, style }
        })
        .collect()
}

#[test]
fn writes_the_probe_when_asked_for() {
    let Ok(out) = std::env::var("PROCRAFT_COMPAT_PROBE_OUT") else { return };
    let rows: Vec<serde_json::Value> = probe(&plain_settings())
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "key": r.setting.key,
                "control": r.setting.control,
                "kept": r.setting.kept,
                "choice": r.setting.choice,
                "least": r.range.map(|r| r.0),
                "most": r.range.map(|r| r.1),
                "finger": r.finger,
                "pen": r.pen,
                "roll": r.roll,
                "style": r.style,
            })
        })
        .collect();
    let curves: Vec<serde_json::Value> = PRESSURE_CURVES
        .iter()
        .map(|(kind, key)| serde_json::json!({ "key": key, "kind": format!("{kind:?}") }))
        .collect();
    let all = serde_json::json!({ "settings": rows, "curves": curves });
    std::fs::write(out, serde_json::to_string_pretty(&all).unwrap()).unwrap();
}

#[test]
fn the_probes_baselines_draw_something_so_no_change_seen_is_not_for_want_of_a_stroke() {
    for (i, brush) in baselines(&plain_settings()).iter().enumerate() {
        let s = seen(brush);
        for (name, stamps) in [("finger", &s.finger), ("pen", &s.pen), ("pen with roll", &s.roll)] {
            assert!(!stamps.is_empty(), "baseline {i}: no stamps under {name}");
            assert!(stamps.len() < 200_000, "baseline {i}: {} stamps under {name}", stamps.len());
        }
        // and the three ways of drawing are three: a pen presses and leans, a finger doesn't
        assert_ne!(s.finger, s.pen, "baseline {i}");
    }
}

/// The cells of the document's table rows (the lines that begin with a key in backticks).
fn table_rows() -> Vec<Vec<String>> {
    DOC.lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| l.trim().trim_matches('|').split('|').map(|c| c.trim().to_owned()).collect())
        .collect()
}

#[test]
fn the_document_has_a_row_for_every_setting_read_one_to_one_and_says_what_drawing_shows() {
    let table = table_rows();
    let rows = probe(&plain_settings());
    let mut wrong = Vec::new();
    for row in &rows {
        let key = format!("`{}`", row.setting.key);
        let Some(cells) = table.iter().find(|c| c.first() == Some(&key) && c.len() == 6) else {
            wrong.push(format!("{key}: no row of the measured table"));
            continue;
        };
        if cells[1] != format!("`{}`", row.setting.control) {
            wrong.push(format!(
                "{key}: the control is {} in the document, `{}` in the code",
                cells[1], row.setting.control
            ));
        }
        if cells[2] != row.setting.kept {
            wrong.push(format!("{key}: the document says it is held {:?}, the code {:?}", cells[2], row.setting.kept));
        }
        let drawn: Vec<&str> = cells[4].split(", ").collect();
        for (word, did) in [("finger", row.finger), ("pen", row.pen), ("roll", row.roll), ("style", row.style)] {
            if drawn.contains(&word) != did {
                wrong.push(format!("{key}: the document says {:?}, drawing shows {word} = {did}", cells[4]));
            }
        }
        if drawn.contains(&"none seen") != !(row.finger || row.pen || row.roll || row.style) {
            wrong.push(format!("{key}: \"none seen\" in the document does not match drawing ({:?})", cells[4]));
        }
    }
    assert!(wrong.is_empty(), "{} rows of the document differ from the code:\n{}", wrong.len(), wrong.join("\n"));
    // and no row for a setting that isn't read any more
    let known: Vec<String> = rows.iter().map(|r| format!("`{}`", r.setting.key)).collect();
    let stale: Vec<&String> =
        table.iter().filter(|c| c.len() == 6).filter_map(|c| c.first()).filter(|k| !known.contains(k)).collect();
    assert!(stale.is_empty(), "rows for settings no longer read one to one: {stale:?}");
}

#[test]
fn the_document_lists_every_pressure_curve_the_reader_goes_by() {
    for (kind, key) in PRESSURE_CURVES {
        assert!(
            DOC.contains(&format!("| `{key}` | {kind:?} |")),
            "{key} ({kind:?}) is not in the document's curve table"
        );
    }
}

/// The other keys the reader goes by or sets aside (those not in the measured table or the curve
/// table): each is in the document's table of keys handled one by one.
const BY_HAND: &[&str] = &[
    "authorName",
    "blendMode",
    "bundledGrainPath",
    "bundledMetallicPath",
    "bundledRoughnessPath",
    "bundledShapePath",
    "burntEdgesBlendMode",
    "burntEdgesBlendModeExtended",
    "color",
    "creationDate",
    "dualBlendMode",
    "dualBlendModeExtended",
    "dynamicsGlaze",
    "dynamicsGlazeType",
    "dynamicsPressureOverall",
    "dynamicsPressureOpacityCurve",
    "dynamicsPressureSizeCurve",
    "dynamicsPressureSpeed",
    "dynamicsRenderType",
    "eraseOpacity",
    "eraseSize",
    "extendedBlend",
    "extendedBlend2",
    "grainBlendMode",
    "grainBlendModeExtended",
    "grainOrientation",
    "importedFromABR",
    "maxSize",
    "metallicGrainInverted",
    "minSize",
    "name",
    "paintOpacity",
    "paintSize",
    "previewRenderDisabled",
    "renderingMaxTransfer",
    "renderingModulatedTransfer",
    "renderingRecursiveMixing",
    "roughnessGrainInverted",
    "savedEraseOpacities",
    "savedEraseSizes",
    "savedPaintOpacities",
    "savedPaintSizes",
    "savedSmudgeOpacities",
    "savedSmudgeSizes",
    "shapeAngle",
    "shapeAzimuth",
    "shapeCount",
    "shapeFilter",
    "shapeFilterMode",
    "shapeInverted",
    "shapeOrientation",
    "shapeRoll",
    "smudgeOpacity",
    "smudgeSize",
    "taperVersion",
    "textureFilter",
    "textureFilterMode",
    "textureInverted",
    "textureOrientation",
    "version",
    // kept with the brush and written out again, drawing nothing here
    "attackRollParameters",
    "bundledHeightPath",
    "dynamicsRollBleedParameters",
    "dynamicsRollBrightnessParameters",
    "dynamicsRollHueParameters",
    "dynamicsRollOpacityParameters",
    "dynamicsRollSaturationParameters",
    "dynamicsRollSecondaryColorParameters",
    "dynamicsRollSizeParameters",
    "plotJitterLongitudinalRoll",
    "plotJitterLongitudinalRollParameters",
    "plotJitterRoll",
    "plotJitterRollParameters",
    "shapeCountRoll",
    "shapeCountRollParameters",
    "shapeScatterRoll",
    "shapeScatterRollParameters",
];

#[test]
fn every_other_key_the_reader_goes_by_or_sets_aside_is_in_the_document() {
    let plain: Vec<&str> = plain_settings().iter().map(|s| s.key).collect();
    for key in BY_HAND {
        assert!(!plain.contains(key), "{key} is in the measured table, not a by-hand one");
        assert!(DOC.contains(&format!("`{key}`")), "{key} is not in the document");
    }
}
