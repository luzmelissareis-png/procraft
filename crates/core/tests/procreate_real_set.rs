#![allow(clippy::expect_used, clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
//! Tests against the real Procreate set this work started from, "gemmsenn most used.brushset".
//!
//! The file is not in the repository, so these tests are `#[ignore]`d: they run only when asked for,
//! and then they fail loudly if the file isn't named, so a run that checked nothing can't look like
//! a pass. They are REAL-FILE tests. The fixture tests (`brushfile.rs` in the engine, and the tests
//! of `brush_files.rs`) check the same cases on sets built inside the tests, and run with every
//! `cargo test`.
//!
//! ```text
//! PROCREATE_SET="/path/to/gemmsenn most used.brushset" \
//!   cargo test -p procraft-core --test procreate_real_set -- --ignored --nocapture
//! ```
//!
//! What they check is what the importer makes of the file (what comes in, in which order, with which
//! second brush, which blend, which stand-ins), and that the stroke engine draws every brush of it,
//! under a finger and a pen, as a finite and bounded number of stamps. They do not check how the
//! strokes LOOK against Procreate's: there is no Procreate here to draw a reference stroke.

use procraft_core::{ImportReport, Note, ReadBrushes, read_any_brushes};
use procraft_engine::brush::Brush;
use procraft_engine::document::BlendMode;
use procraft_engine::input::{Pointer, Sample};
use procraft_engine::stroke::{Stamp, StrokeBuilder};

/// The set's list, in order: what Procreate shows. (A name's spaces are as the file has them.)
const IN_ORDER: [&str; 20] = [
    "Bellerive",
    "Watercolor edge",
    "Basic round",
    " Whispy",
    "Kombu",
    "Color Dynamics",
    "Firetail",
    "Lineart",
    "Fahan",
    "Canvas Texture",
    "Fine Liner",
    "Color Dynamics Square",
    "Soft Brush 1",
    "Hard Airbrush",
    "Flat Rake",
    "Purplestar",
    "Rough Texture",
    "Soft Round Texture",
    "Spectra",
    "Streaky Rull",
];

/// The five brushes that come with a second one, the second's name, and how the file combines the
/// two strokes (the layers' blend mode its `dualBlendMode` numbers; Firetail's file says 19 in the
/// older key and 34 in the newer one, both Darken).
const COMBINED: [(&str, &str, BlendMode); 5] = [
    ("Watercolor edge", "Studio Pen 1 1", BlendMode::Normal),
    ("Kombu", "Kombu", BlendMode::Normal),
    ("Firetail", "Firetail", BlendMode::Darken),
    ("Lineart", "Shearwater", BlendMode::ColorDodge),
    ("Fahan", "Fahan", BlendMode::LinearBurn),
];

/// The four whose file holds a raw spacing of zero.
const ZERO_SPACING: [&str; 4] = ["Fine Liner", "Canvas Texture", "Bellerive", "Watercolor edge"];

fn read() -> (Vec<Brush>, ImportReport) {
    let path = std::env::var("PROCREATE_SET").expect(
        "these are real-file tests: set PROCREATE_SET to the path of \"gemmsenn most used.brushset\" (see the top of this file)",
    );
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("can't read {path}: {e}"));
    let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned());
    match read_any_brushes(&bytes, name).expect("the file reads as brushes") {
        ReadBrushes::Set { brushes, report, .. } => (brushes, report.expect("a set file comes with its report")),
        _ => panic!("the file doesn't read as a set"),
    }
}

fn named<'a>(brushes: &'a [Brush], name: &str) -> &'a Brush {
    brushes.iter().find(|b| b.name == name).unwrap_or_else(|| panic!("no brush called {name:?}"))
}

/// A stroke across 700 px, wiggling: as a finger lays it (full pressure, no tilt) or a pen does
/// (pressure, tilt, azimuth and roll all changing).
fn trace(pen: bool, samples: usize) -> Vec<Sample> {
    (0..=samples)
        .map(|i| {
            let t = i as f32 / samples as f32;
            let at = procraft_engine::geom::Vec2::new(40.0 + 700.0 * t, 200.0 + 80.0 * (t * 9.0).sin());
            let mut s = Sample::at(at, if pen { 0.05 + 0.95 * t } else { 1.0 }, i as f64 * 150.0 / samples as f64);
            if pen {
                s.tilt = 1.3 * t;
                s.azimuth = 6.0 * t;
                s.roll = 3.0 * t;
            }
            s
        })
        .collect()
}

fn stamps_of(brush: &Brush, diameter: f32, pen: bool, samples: usize) -> Vec<Stamp> {
    let mut builder = StrokeBuilder::new(brush.clone(), diameter, if pen { Pointer::Stylus } else { Pointer::Finger });
    let mut stamps = builder.add(&trace(pen, samples));
    stamps.extend(builder.finish());
    stamps
}

fn finite(stamp: &Stamp) -> bool {
    !format!("{stamp:?}")
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '.'))
        .any(|t| matches!(t, "NaN" | "inf" | "-inf"))
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn the_lists_twenty_brushes_come_in_in_the_lists_order_and_nothing_else_does() {
    let (brushes, report) = read();
    let names: Vec<&str> = brushes.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, IN_ORDER);
    // none of the 20 failed, no folder is named twice, and none holds a brush the list leaves out
    // (the reset copies and the second brushes sit inside the 20 folders, not beside them)
    assert_eq!((report.listed, report.brushes.len()), (20, 20));
    assert!(report.failed.is_empty(), "failed: {:?}", report.failed);
    assert!(report.repeated.is_empty() && report.unlisted.is_empty(), "{report:?}");
    // the file's 274 entries hold 217 names: Procreate writes each of its empty `.empty` markers twice.
    // Those repeats are the same (empty) file twice, so they are no conflict and are not reported
    assert_eq!(report.repeated_entries, 0);
    let bytes = std::fs::read(std::env::var("PROCREATE_SET").unwrap()).unwrap();
    let zip = procraft_engine::zip::ZipReader::new(&bytes).unwrap();
    assert_eq!((zip.names().count(), zip.repeated_names(), zip.repeated_entries()), (274, 57, 0));
    assert!(zip.names().filter(|n| zip.names().filter(|m| m == n).count() > 1).all(|n| n.ends_with(".empty")));
    // the 20 are 20 different brushes (a reset copy read as a brush would repeat a name)
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 20);
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn the_five_combined_brushes_come_with_their_second_brush_and_the_files_blend() {
    let (brushes, report) = read();
    for (name, second, blend) in COMBINED {
        let brush = named(&brushes, name);
        let got = brush.secondary.as_ref().unwrap_or_else(|| panic!("{name} has no second brush"));
        assert_eq!(got.name, second, "{name}'s second");
        assert_eq!(brush.setting("dual_blend"), blend.id() as f32, "how {name} combines its two strokes");
        // the second's own settings are its own, not the first's: it is a brush of its own
        assert!(got.secondary.is_none(), "{name}: a second brush with a second");
        let told = report.brushes.iter().find(|b| b.name == name).unwrap();
        assert!(
            !told.notes.iter().chain(&told.second).any(|n| matches!(n, Note::NoSecond(_) | Note::Refused(..))),
            "{name}: {told:?}"
        );
    }
    // and no brush besides these five has one
    for brush in &brushes {
        let combined = COMBINED.iter().any(|(n, _, _)| *n == brush.name);
        assert_eq!(brush.secondary.is_some(), combined, "{}", brush.name);
    }
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn the_four_zero_spacing_brushes_read_as_the_least_spacing_and_draw_bounded_finite_stamps() {
    let (brushes, _) = read();
    for name in ZERO_SPACING {
        let brush = named(&brushes, name);
        assert!(brush.spacing.is_finite() && brush.spacing >= 0.0, "{name}: spacing {}", brush.spacing);
        for (pen, samples, diameter) in
            [(false, 60, 40.0), (true, 60, 4.0), (false, 700, brush.max_size.max(1.0)), (true, 8, 400.0)]
        {
            let stamps = stamps_of(brush, diameter, pen, samples);
            let what =
                format!("{name}: {} with {samples} samples at {diameter} px", if pen { "a pen" } else { "a finger" });
            // a stamp every quarter pixel at the most (the engine's least step), as many times over
            // as the brush's count: finite however the spacing reads
            let most = (760.0_f32 / 0.25) as usize * procraft_engine::studio::MAX_COUNT as usize;
            assert!(!stamps.is_empty(), "{what}: nothing drawn");
            assert!(stamps.len() <= most, "{what}: {} stamps", stamps.len());
            assert!(stamps.iter().all(finite), "{what}: a stamp that is not a number");
        }
    }
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn every_brush_and_every_second_brush_draws_bounded_finite_stamps_under_a_finger_and_a_pen() {
    let (brushes, _) = read();
    let most = (760.0_f32 / 0.25) as usize * procraft_engine::studio::MAX_COUNT as usize;
    for brush in &brushes {
        for component in std::iter::once(brush).chain(brush.secondary.as_deref()) {
            for (pen, samples, diameter) in
                [(false, 60, 40.0), (true, 60, 4.0), (false, 700, component.max_size.max(1.0)), (true, 8, 400.0)]
            {
                let stamps = stamps_of(component, diameter, pen, samples);
                let what = format!(
                    "{}: {} with {samples} samples at {diameter} px",
                    component.name,
                    if pen { "a pen" } else { "a finger" }
                );
                assert!(stamps.len() <= most, "{what}: {} stamps", stamps.len());
                assert!(stamps.iter().all(finite), "{what}: a stamp that is not a number");
            }
        }
    }
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn pictures_the_file_doesnt_hold_are_told_of_brush_by_brush_not_hidden() {
    let (brushes, report) = read();
    // every picture a brush (or its second) names by a stock file, that the set doesn't hold, is
    // reported against that brush: as a plain preset (drawn as ours, the same plain thing) or as a
    // stand-in (ours drawn for Procreate's picture: different)
    let mut with_stock = 0;
    let mut stand_ins: Vec<(String, String, String)> = Vec::new();
    let mut presets = 0;
    for brush in &brushes {
        let told = report.brushes.iter().find(|b| b.name == brush.name).unwrap();
        assert_eq!(told.name, brush.name);
        let mut any = false;
        for (who, component, notes) in
            [("", Some(brush), &told.notes), (" (its second)", brush.secondary.as_deref(), &told.second)]
        {
            let Some(component) = component else { continue };
            for (label, stock) in [
                ("shape", &component.stock.shape),
                ("grain", &component.stock.grain),
                ("metallic", &component.stock.metallic),
                ("roughness", &component.stock.roughness),
            ] {
                let Some(stock) = stock else { continue };
                any = true;
                let said = notes.iter().find(|n| match n {
                    Note::StandIn(_, name) | Note::Preset(_, name) => *name == stock.name,
                    _ => false,
                });
                let Some(said) = said else {
                    panic!(
                        "{}{who}: the {label} {:?} comes with Procreate and isn't said to: {told:?}",
                        brush.name, stock.name
                    )
                };
                match said {
                    Note::StandIn(..) => {
                        stand_ins.push((format!("{}{who}", brush.name), label.to_owned(), stock.name.clone()))
                    }
                    _ => presets += 1,
                }
            }
        }
        with_stock += usize::from(any);
    }
    for (brush, label, name) in &stand_ins {
        println!("stand-in: {brush}: {label} {name}");
    }
    println!(
        "{with_stock} brushes name a picture that comes with Procreate; {} brushes draw with a stand-in ({} pictures); {presets} plain presets",
        report.approximated(),
        stand_ins.len()
    );
    assert_eq!(report.approximated(), {
        let mut names: Vec<&str> = stand_ins.iter().map(|(b, _, _)| b.trim_end_matches(" (its second)")).collect();
        names.sort_unstable();
        names.dedup();
        names.len()
    });
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn print_what_the_import_tells() {
    let (_, report) = read();
    for line in report.lines() {
        println!("{line}");
    }
    if let Some(told) = report.told() {
        println!("---- told to the person:\n{told}");
    }
}

/// The 12 barrel-roll responses of Procreate's newer brushes, and the 4 roll switches, that nothing
/// here draws by (a pen that gives no roll never uses them) but that a brush shared again holds.
const ROLL_SETTINGS: [&str; 16] = [
    "attackRollParameters",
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

fn plain_pictures(brush: &Brush) -> procraft_engine::brushfile::Pictures<'static> {
    procraft_engine::brushfile::Pictures {
        shape_png: b"shape",
        grain_png: None,
        metallic_png: None,
        roughness_png: None,
        thumbnail_png: b"thumb",
        author_png: None,
        signature_png: None,
        secondary: brush.secondary.as_ref().map(|s| Box::new(plain_pictures(s))),
    }
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn settings_no_control_here_is_for_are_kept_not_lost_and_go_out_with_the_brush_again() {
    let (brushes, report) = read();
    // nothing the file holds is lost: what no control is for is carried
    assert!(report.unread.is_empty(), "lost: {:?}", report.unread);
    // the 25 brush files of the set (20 and the 5 seconds) each hold the 16 roll settings
    for name in ROLL_SETTINGS {
        let held = report.carried.iter().find(|(k, _)| k == name).map(|(_, n)| *n);
        assert_eq!(held, Some(25), "{name}");
    }
    for brush in &brushes {
        for component in std::iter::once(brush).chain(brush.secondary.as_deref()) {
            for name in ROLL_SETTINGS {
                assert!(component.carried.iter().any(|(k, _)| k == name), "{}: {name} not carried", component.name);
            }
        }
    }
    // written out as a set and read once more, each brush (and second) holds the same carried
    // settings, whole
    let list: Vec<(&Brush, &str, _)> = brushes.iter().map(|b| (b, "", plain_pictures(b))).collect();
    let file = procraft_engine::brushfile::write_set("round trip", &list, |i| format!("B{i}"));
    let set = procraft_engine::brushfile::SetFile::open(&file).unwrap();
    assert!(set.repeated.is_empty() && set.unlisted.is_empty());
    for (i, brush) in brushes.iter().enumerate() {
        let back = set.read(&format!("B{i}")).unwrap();
        assert!(back.unread.is_empty(), "{}: lost on the way out: {:?}", brush.name, back.unread);
        assert_eq!(back.carried, brush.carried, "{}", brush.name);
        let second = brush.secondary.as_deref().map(|s| &s.carried);
        assert_eq!(back.secondary.as_deref().map(|s| &s.carried), second, "{}'s second", brush.name);
    }
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn every_setting_the_file_holds_a_control_for_goes_out_and_comes_back_the_same() {
    let (brushes, _) = read();
    let bytes = std::fs::read(std::env::var("PROCREATE_SET").unwrap()).unwrap();
    let original = procraft_engine::brushfile::SetFile::open(&bytes).unwrap();
    let list: Vec<(&Brush, &str, _)> = brushes.iter().map(|b| (b, "", plain_pictures(b))).collect();
    let file = procraft_engine::brushfile::write_set("round trip", &list, |i| format!("B{i}"));
    let again = procraft_engine::brushfile::SetFile::open(&file).unwrap();
    let mut differing = Vec::new();
    let mut told = Vec::new();
    let mut compared = 0;
    for (i, folder) in original.folders.iter().enumerate() {
        let (before, after) = (original.read(folder).unwrap(), again.read(&format!("B{i}")).unwrap());
        let pairs =
            std::iter::once((&before, &after)).chain(before.secondary.as_deref().zip(after.secondary.as_deref()));
        for (before, after) in pairs {
            for (control, value) in &before.settings {
                compared += 1;
                let now = after.settings.iter().find(|(c, _)| c == control).map(|(_, v)| *v);
                // a number past the end of its control is held at the end, and told of (see the test
                // for that): both ways the end is what the brush has
                if let Some(held) = procraft_engine::brushfile::held_at_the_end(control, *value) {
                    told.push(format!(
                        "{}: {} {:.3} in the file, held at {:.3}",
                        before.name, held.key, held.file, held.held
                    ));
                    let at_the_end =
                        now.is_some_and(|v| procraft_engine::brushfile::held_at_the_end(control, v).is_none());
                    assert!(at_the_end, "{}: {control} came back as {now:?}", before.name);
                    continue;
                }
                if now.is_none_or(|v| (v - value).abs() > 1e-3 * value.abs().max(1.0)) {
                    differing.push(format!("{}: {control}: {value} -> {now:?}", before.name));
                }
            }
        }
    }
    println!(
        "{compared} settings compared; {} differ; {} held at the end of a control: {told:?}",
        differing.len(),
        told.len()
    );
    for d in differing.iter().take(40) {
        println!("  {d}");
    }
    assert!(differing.is_empty(), "{} settings changed on the way out and back", differing.len());
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn a_setting_past_the_end_of_its_control_is_told_of_and_held_at_the_end() {
    let (brushes, report) = read();
    let named = |name: &str| brushes.iter().position(|b| b.name == name).unwrap_or_else(|| panic!("no {name}"));
    let held: Vec<(&str, &procraft_engine::brushfile::Held)> = Vec::new();
    let _ = held;
    // what the report tells: each brush's notes of this kind
    let mut told: Vec<(String, String)> = Vec::new();
    for about in &report.brushes {
        for note in about.notes.iter().chain(&about.second) {
            if let procraft_core::Note::Held { key, file, held } = note {
                told.push((about.name.clone(), format!("{key}: {file} -> {held}")));
            }
        }
    }
    println!("held at the end of a control: {told:#?}");
    assert_eq!(report.limited(), 1, "{told:?}");
    // Canvas Texture's lateral and linear jitters are 200% of what the control holds (3 for the
    // control's end: 13.784 = 3 x 2^2.2), and nothing else in the set is past an end
    let canvas: Vec<_> = told.iter().filter(|(name, _)| name == "Canvas Texture").map(|(_, t)| t.as_str()).collect();
    assert_eq!(canvas.len(), told.len(), "{told:?}");
    assert!(canvas.iter().any(|t| t.starts_with("plotJitter: 13.784 -> 3")), "{canvas:?}");
    assert!(canvas.iter().any(|t| t.starts_with("plotJitterLongitudinal: 13.784 -> 3")), "{canvas:?}");
    // and the brush draws with the end (one, on the control's own scale)
    let b = &brushes[named("Canvas Texture")];
    assert_eq!((b.setting("jitter_lateral"), b.setting("jitter_linear")), (1.0, 1.0));
    // the account for the person names it, and says it is not a stand-in
    let told_to_person = report.told().expect("something to tell");
    assert!(
        told_to_person.contains("Settings held at the end of a control: \u{201c}Canvas Texture\u{201d}"),
        "{told_to_person}"
    );
    let lines = report.lines().join("\n");
    assert!(lines.contains("Canvas Texture: plotJitter is 13.784 in the file"), "{lines}");
    // (the eight brushes with stand-in pictures are still the eight)
    assert_eq!(report.approximated(), 8);
}

/// A grey picture `side` square (a gradient), as a PNG.
fn grey_png(side: u32, tilt: u32) -> Vec<u8> {
    let pixels: Vec<u8> =
        (0..side * side).map(|i| (((i % side) * tilt + (i / side) * (255 - tilt)) / side % 256) as u8).collect();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, side, side);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("a PNG header");
    writer.write_image_data(&pixels).expect("PNG data");
    writer.finish().expect("a PNG");
    out
}

/// The brushes of the top set of a session's kept library (an import goes to the top) as the JSON it
/// keeps them in.
fn kept(session: &procraft_core::CanvasSession) -> Vec<serde_json::Value> {
    let json: serde_json::Value = serde_json::from_str(&session.saved_brush_library()).expect("JSON");
    let sets = json.get("sets").unwrap_or(&json).as_array().expect("a list of sets").clone();
    sets.first().and_then(|set| set["brushes"].as_array().cloned()).expect("a top set with brushes")
}

/// The pictures a kept brush names (and its second's, with "second " before the kind): the kind, the
/// name as its file gave it and whether the person supplied it.
fn pictures_named(brush: &serde_json::Value, second: bool) -> Vec<(String, String, bool)> {
    let supplied: Vec<&str> =
        brush["supplied"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
    let mut out = Vec::new();
    for role in ["shape", "grain", "metallic", "roughness"] {
        if let Some(name) = brush[format!("{role}_stock")].get(0).and_then(|n| n.as_str()) {
            out.push((
                format!("{}{role}", if second { "second " } else { "" }),
                name.to_owned(),
                supplied.contains(&role),
            ));
        }
    }
    if let Some(s) = brush.get("secondary").filter(|s| s.is_object()) {
        out.extend(pictures_named(s, true));
    }
    out
}

/// Procreate's plain presets, which are not missing pictures: ours draws the same plain thing.
const PLAIN_PRESETS: [&str; 4] =
    ["brush-preset-hard.png", "brush-preset-soft.png", "brush-preset-medium-hard.png", "brush-preset-blank.png"];

/// The distinct pictures (by the last part of the name, in lower case) named, not plain presets, and
/// not supplied.
fn still_missing(brushes: &[serde_json::Value]) -> std::collections::BTreeSet<String> {
    brushes
        .iter()
        .flat_map(|b| pictures_named(b, false))
        .filter(|(_, _, supplied)| !supplied)
        .map(|(_, name, _)| name.rsplit('/').next().unwrap_or(&name).to_lowercase())
        .filter(|name| !PLAIN_PRESETS.contains(&name.as_str()))
        .collect()
}

#[test]
#[ignore = "needs the real set: see the top of the file"]
fn a_picture_supplied_under_a_name_the_real_set_gives_reaches_exactly_the_brushes_that_name_it() {
    let path = std::env::var("PROCREATE_SET").expect("set PROCREATE_SET (see the top of this file)");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("can't read {path}: {e}"));
    let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned());
    let session = procraft_core::CanvasSession::new(64, 64);
    assert!(session.import_any_brushes(bytes, name, 0).is_some(), "the set comes in");
    let told = session.take_import_report().expect("the import tells what stands in");
    // the import names the pictures to supply, by the file names to supply them under: the first few
    // for the person, all of them (18, one is used by two brushes) in the log
    assert!(told.contains("Pictures the file names and doesn't hold: Bellerive_Shape.png (1 brush)"), "{told}");
    assert!(told.contains("and 12 more"), "{told}");
    let (_, report) = read();
    let missing = report.missing_pictures();
    assert_eq!(missing.len(), 18, "{missing:?}");
    assert!(missing.contains(&("Shearwater_Shape.png".to_owned(), 2)), "{missing:?}");
    assert!(missing.contains(&("Fahan_Grain.png".to_owned(), 1)), "one brush names it twice: {missing:?}");
    let lines = report.lines().join("\n");
    assert!(lines.contains("Shearwater_Shape.png (2)") && lines.contains("Gouache-Wash.jpg (1)"), "{lines}");
    let before = kept(&session);
    assert_eq!(before.len(), 20, "the set's twenty brushes are the top set");
    // 18 distinct pictures are named and none is supplied
    assert_eq!(still_missing(&before).len(), 18, "{:?}", still_missing(&before));
    assert!(before.iter().all(|b| pictures_named(b, false).iter().all(|(_, _, supplied)| !supplied)));
    // (a brush that names a stock shape keeps none of its own: a stand-in is made again from the name)
    assert!(
        before.iter().filter(|b| !b["shape_stock"].is_null()).all(|b| b["shape_source"].is_null()),
        "a brush naming a stock shape holds no picture of its own for it"
    );

    // the shape picture of Lineart and Purplestar, from a phone's folder: other capitals, same name
    session.import_any_brushes(grey_png(512, 40), Some("shearwater_shape.PNG".into()), 0);
    let said = session.take_import_report().expect("what came of it is told");
    assert!(said.contains("is now used by 2 brushes"), "{said}");
    assert!(
        said.contains("\u{201c}Lineart\u{201d} (shape)") && said.contains("\u{201c}Purplestar\u{201d} (shape)"),
        "{said}"
    );
    // Fahan's grain is named by the brush and by its second
    session.import_any_brushes(grey_png(256, 90), Some("Fahan_Grain.png".into()), 0);
    let said = session.take_import_report().expect("told");
    assert!(said.contains("is now used by 1 brush"), "{said}");
    assert!(said.contains("\u{201c}Fahan\u{201d} (grain, grain of its dual brush)"), "{said}");
    println!("{said}");

    let after = kept(&session);
    assert_eq!(after.len(), 20);
    // 18 pictures were missing: two of them are supplied now
    assert_eq!(still_missing(&after).len(), 16, "{:?}", still_missing(&after));
    for (was, now) in before.iter().zip(&after) {
        let name = now["name"].as_str().expect("a name");
        match name {
            "Lineart" | "Purplestar" => {
                let shape = pictures_named(now, false).into_iter().find(|(kind, ..)| kind == "shape").expect("a shape");
                assert!(shape.2, "{name}'s shape is supplied: {shape:?}");
                assert!(now["shape_source"].is_string(), "{name} keeps the picture itself");
                // its other pictures are as they were (Lineart's second's shape is another picture, still missing)
                let others = |b: &serde_json::Value| {
                    pictures_named(b, false).into_iter().filter(|(kind, ..)| kind != "shape").collect::<Vec<_>>()
                };
                assert_eq!(others(now), others(was), "{name}");
            }
            "Fahan" => {
                let named = pictures_named(now, false);
                for (kind, picture, supplied) in &named {
                    let is_grain = picture.ends_with("Fahan_Grain.png");
                    assert_eq!(*supplied, is_grain, "{name}: {kind} {picture}");
                }
                assert_eq!(named.iter().filter(|(_, _, supplied)| *supplied).count(), 2, "{named:?}");
                assert!(now["grain_source"].is_string() && now["secondary"]["grain_source"].is_string());
            }
            _ => assert_eq!(now, was, "{name} changed, though no picture supplied is named by it"),
        }
    }
}
