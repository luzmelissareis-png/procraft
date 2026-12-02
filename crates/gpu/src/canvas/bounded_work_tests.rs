#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use procraft_engine::geom::Vec2;

fn wet_style() -> StrokeStyle {
    StrokeStyle {
        wet_pull: Some(0.8),
        load: 0.2,
        dilution: 0.4,
        grade: 0.3,
        ..StrokeStyle::new(StrokeTool::Paint, [0.8, 0.2, 0.1], 0.8)
    }
}

fn stamps(count: usize, same_frame: bool) -> Vec<Stamp> {
    (0..count)
        .map(|i| Stamp {
            time_ms: if same_frame { 0.0 } else { i as f64 * 20.0 },
            distance: i as f32 * 0.1,
            ..Stamp::round(Vec2::new(8.0 + (i % 48) as f32, 16.0 + (i % 29) as f32), 1.0, 0.4)
        })
        .collect()
}

#[test]
fn long_wet_redraw_uniforms_fit_one_piece() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let mut doc = Document::new(64, 64);
    let mut canvas = Canvas::new(&gpu, &doc).unwrap();
    let id = doc.current();
    canvas.begin_stroke(id, wet_style());
    canvas.add_stamps(&stamps(6000, false));
    canvas.end_stroke();
    canvas.render(&gpu, &mut doc, None);
    gpu.flush();
    let bytes = canvas.smudge_params.size() + canvas.wet_params.size();
    eprintln!("6000 stamps: {bytes} uniform bytes, {} early submissions", canvas.pieces_sent());
    assert_eq!(gpu.errors(), 0);
    assert!(canvas.read_layer(&gpu, id).unwrap().chunks_exact(4).any(|p| p[3] != 0));
    assert!(bytes <= 3 << 20, "uniform buffers grew to {bytes} bytes");
}

#[test]
fn one_input_frame_keeps_only_an_incomplete_wet_pass() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let mut doc = Document::new(64, 64);
    let mut canvas = Canvas::new(&gpu, &doc).unwrap();
    canvas.begin_stroke(doc.current(), wet_style());
    canvas.add_stamps(&stamps(6000, true));
    canvas.render(&gpu, &mut doc, None);
    gpu.flush();
    assert_eq!(gpu.errors(), 0);
    let pending = canvas.smudge.as_ref().unwrap().pending.len();
    assert!(pending < WET_PASS_MOST, "held {pending} stamps");
}

#[test]
fn releasing_completed_passes_preserves_the_whole_strokes_groups() {
    fn groups(stamps: &[(StampInstance, [f32; 8], Paced)], preview: bool) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut key = None;
        for s in stamps {
            let frame = wet_pass(s.2.time_ms, preview);
            if key != Some(frame) || out.last().is_none_or(|g| g.len() == WET_PASS_MOST) {
                out.push(Vec::new());
            }
            out.last_mut().unwrap().push(s.2.distance as usize);
            key = Some(frame);
        }
        out
    }
    for preview in [false, true] {
        for pattern in 0..7 {
            let all: Vec<_> = (0..1057)
                .map(|i| {
                    let time_ms = match pattern {
                        0 => 0.0,
                        1 => i as f64 * 20.0,
                        2 => i as f64 * 0.3,
                        3 => (i / 65) as f64 * 20.0,
                        4 => (i % 3) as f64 * 20.0,
                        5 => -(i as f64) * 0.3,
                        _ => ((i / 129) % 2) as f64 * 20.0,
                    };
                    (bytemuck::Zeroable::zeroed(), [0.0; 8], Paced { time_ms, distance: i as f32 })
                })
                .collect();
            let expected = groups(&all, preview);
            for batch in [1, 2, 63, 64, 65, 255, 512] {
                let mut pending = Vec::new();
                let mut actual = Vec::new();
                for chunk in all.chunks(batch) {
                    pending.extend_from_slice(chunk);
                    let ready = ready_wet_stamps(&pending, preview);
                    actual.extend(groups(&pending[..ready], preview));
                    pending.drain(..ready);
                    assert!(pending.len() < WET_PASS_MOST);
                }
                actual.extend(groups(&pending, preview));
                assert_eq!(expected, actual, "pattern {pattern}, batch {batch}, preview {preview}");
            }
        }
    }
}

#[test]
fn uniform_capacity_counts_the_largest_submission() {
    let full = IRect::from_size(64, 64);
    let ops = |count| {
        vec![Op::Stamps {
            instances: vec![bytemuck::Zeroable::zeroed(); count],
            wet: vec![[1.0; 8]; count],
            picks: vec![None; count],
            times: vec![Paced { time_ms: 0.0, distance: 0.0 }; count],
            style: wet_style(),
            layer: Document::new(64, 64).current(),
            clear: true,
            pencil: false,
            second: false,
        }]
    };
    let split = |count| in_pieces(ops(count), full, WORK_AT_ONCE, STAMPS_AT_ONCE);
    let one = piece_uniform_counts(&split(6000), full, WORK_AT_ONCE, 0);
    let twice = piece_uniform_counts(&split(12000), full, WORK_AT_ONCE, 0);
    assert_eq!(one, twice);
    assert!(one.0 < 1024 && one.1 < 512, "{one:?}");
    let whole = piece_uniform_counts(&ops(6000), full, u64::MAX, 0);
    assert!(whole.0 > 12000 && whole.1 > 6000);
}

#[test]
fn wet_passes_draw_identically_across_work_and_upload_boundaries() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    for same_frame in [false, true] {
        let all = stamps(513, same_frame);
        let draw = |work, upload| {
            let mut doc = Document::new(64, 64);
            let mut canvas = Canvas::new(&gpu, &doc).unwrap();
            canvas.set_work_at_once(work);
            canvas.set_stamps_at_once(upload);
            let id = doc.current();
            canvas.begin_stroke(id, wet_style());
            canvas.add_stamps(&all[..200]);
            canvas.render(&gpu, &mut doc, None);
            canvas.replace_stamps(&all);
            canvas.end_stroke();
            canvas.render(&gpu, &mut doc, None);
            let pixels = canvas.read_layer(&gpu, id).unwrap();
            assert_eq!(gpu.errors(), 0);
            assert!(pixels.chunks_exact(4).any(|p| p[3] != 0));
            pixels
        };
        let expected = draw(u64::MAX, STAMPS_AT_ONCE);
        for (work, upload) in [(WORK_AT_ONCE, STAMPS_AT_ONCE), (1, STAMPS_AT_ONCE), (WORK_AT_ONCE, 63)] {
            assert_eq!(expected, draw(work, upload), "work {work}, upload {upload}, same frame {same_frame}");
        }
    }
}

#[test]
fn a_small_second_stroke_does_not_allocate_the_whole_canvas() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let mut doc = Document::new(1024, 1024);
    let mut canvas = Canvas::new(&gpu, &doc).unwrap();
    let style = StrokeStyle::new(StrokeTool::Paint, [0.4, 0.2, 0.8], 0.7);
    canvas.begin_dual_stroke(doc.current(), style, SecondStroke { style, mode: 1, threshold: -1.0 });
    let dot = Stamp::round(Vec2::new(780.0, 790.0), 12.0, 0.8);
    canvas.add_second_stamps(&[dot]);
    canvas.add_stamps(&[dot]);
    canvas.render(&gpu, &mut doc, None);
    gpu.flush();
    let tex = canvas.second_stroke.get(&gpu.device).0;
    let bytes = u64::from(tex.width()) * u64::from(tex.height()) * 8;
    assert!(bytes <= 1 << 20, "second texture: {bytes} bytes");
    let backup = canvas.second_stroke.backup.made().unwrap();
    assert!(backup.width() < 64 && backup.height() < 64);
    assert_eq!(gpu.errors(), 0);
}

#[test]
fn a_second_covering_the_canvas_does_not_keep_an_extra_backup() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let mut doc = Document::new(768, 640);
    let mut canvas = Canvas::new(&gpu, &doc).unwrap();
    let style = StrokeStyle::new(StrokeTool::Paint, [0.4, 0.2, 0.8], 0.7);
    canvas.begin_dual_stroke(doc.current(), style, SecondStroke { style, mode: 1, threshold: -1.0 });
    let dot = Stamp::round(Vec2::new(550.0, 350.0), 12.0, 0.8);
    canvas.add_second_stamps(&[dot]);
    canvas.render(&gpu, &mut doc, None);
    canvas.add_second_stamps(&[Stamp::round(Vec2::new(384.0, 320.0), 800.0, 0.8)]);
    canvas.render(&gpu, &mut doc, None);
    assert!(canvas.second_stroke.direct);
    assert!(canvas.second_stroke.backup.made().is_none());
    assert_eq!(gpu.errors(), 0);
}

/// A dual stroke on a 768 x 640 canvas, drawn a stamp a frame and then again as the stroke ends,
/// committed, undone and redone: its first of `kind` (0 plain paint, 1 laid in place, 2 wet paint)
/// and its second of `rendering`; every frame's composite and the committed layer. The second is
/// kept in a texture of the whole canvas (`full_texture`) or in its window, the first's pixels
/// under it kept aside `part_bytes` at a time; smudge and wet paint work in windows of
/// `smudge_most` bytes if that is given.
fn dual_stroke(
    gpu: &Gpu,
    kind: usize,
    rendering: Rendering,
    (full_texture, part_bytes, smudge_most): (bool, u64, Option<u64>),
) -> Vec<Vec<u8>> {
    let first = match kind {
        0 => StrokeStyle::new(StrokeTool::Paint, [0.8, 0.2, 0.1], 0.7),
        1 => StrokeStyle { laid_in_place: true, ..wet_style().dry() },
        _ => wet_style(),
    };
    let mut doc = Document::new(768, 640);
    let mut canvas = Canvas::new(gpu, &doc).unwrap();
    canvas.second_part_bytes = part_bytes;
    if let Some(most) = smudge_most {
        canvas.smudge_most = most;
    }
    let id = doc.current();
    let selection: Vec<u8> = (0..768 * 640).map(|i| if i % 768 < 525 { 255 } else { 90 }).collect();
    canvas.set_selection(gpu, Some(&selection));
    canvas.begin_dual_stroke(
        id,
        first,
        SecondStroke {
            style: StrokeStyle { rendering, grain: Some(0), grain_depth: 0.4, ..first.as_second() },
            mode: [0, 1, 26][kind],
            threshold: if kind == 1 { 0.3 } else { -1.0 },
        },
    );
    canvas.render(gpu, &mut doc, None);
    if full_texture {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let full = canvas.full();
        canvas.second_stroke.grow(&gpu.device, &mut encoder, full, full, None);
        gpu.queue.submit([encoder.finish()]);
    }
    let mut snapshots = Vec::new();
    let mut primary = Vec::new();
    let mut secondary = Vec::new();
    for (i, (x, y)) in [(550.25, 350.5), (495.5, 255.25), (735.5, 610.25)].into_iter().enumerate() {
        let stamp =
            Stamp { time_ms: i as f64 * 20.0, angle: 0.7, roundness: 0.6, ..Stamp::round(Vec2::new(x, y), 28.0, 0.55) };
        let second = Stamp { center: stamp.center + Vec2::new(8.0, 4.0), ..stamp };
        primary.push(stamp);
        secondary.push(second);
        canvas.add_second_stamps(&[second]);
        canvas.add_stamps(&[stamp]);
        canvas.render(gpu, &mut doc, None);
        snapshots.push(canvas.read_composite(gpu).unwrap());
    }
    canvas.replace_second_stamps(&secondary);
    canvas.replace_stamps(&primary);
    canvas.end_stroke();
    canvas.render(gpu, &mut doc, None);
    let committed = canvas.read_layer(gpu, id).unwrap();
    assert!(committed.chunks_exact(4).any(|p| p[3] != 0));
    snapshots.push(committed.clone());
    canvas.undo();
    canvas.render(gpu, &mut doc, None);
    assert!(canvas.read_layer(gpu, id).unwrap().iter().all(|&v| v == 0));
    canvas.redo();
    canvas.render(gpu, &mut doc, None);
    assert_eq!(canvas.read_layer(gpu, id).unwrap(), committed);
    assert_eq!(gpu.errors(), 0);
    snapshots
}

/// How many bytes differ between two series of pixels.
fn differences(a: &[Vec<u8>], b: &[Vec<u8>]) -> Vec<usize> {
    a.iter().zip(b).map(|(a, b)| a.iter().zip(b).filter(|(a, b)| a != b).count()).collect()
}

#[test]
fn second_window_matches_full_texture_during_growth_commit_and_undo() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    for kind in 0..3 {
        for rendering in [Rendering::BuildUp, Rendering::Strongest, Rendering::Gradual, Rendering::Capped] {
            let expected = dual_stroke(&gpu, kind, rendering, (true, BAND_BYTES, None));
            // the window with the first's pixels kept aside whole, in parts of 16 rows, of a row, and
            // (paint laid by a rule aside) as parts of the smallest the bytes allow
            for part_bytes in [BAND_BYTES, 768 * 8 * 16, 768 * 8, 1] {
                let actual = dual_stroke(&gpu, kind, rendering, (false, part_bytes, None));
                assert!(
                    differences(&expected, &actual).iter().all(|&d| d == 0),
                    "kind {kind}, rendering {rendering:?}, parts of {part_bytes} bytes"
                );
            }
        }
    }
}

#[test]
fn dual_strokes_of_wet_paint_come_out_the_same_in_small_smudge_windows() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    // a 768 x 640 layer takes 1.9 MB: windows of 48 kB (16 rows, 8 for paint that keeps both
    // amounts) cut each stamp's work, and the whole stroke's put together, into many
    for kind in [1, 2] {
        for rendering in [Rendering::BuildUp, Rendering::Gradual] {
            let roomy = dual_stroke(&gpu, kind, rendering, (false, BAND_BYTES, None));
            for most in [48 << 10, 200 << 10] {
                let small = dual_stroke(&gpu, kind, rendering, (false, BAND_BYTES, Some(most)));
                assert!(
                    differences(&roomy, &small).iter().all(|&d| d == 0),
                    "kind {kind}, rendering {rendering:?}, windows of {most} bytes"
                );
            }
        }
    }
}

// ---- bands: strokes laid by a mode, and undo and redo, a band of the canvas at a time ----------

#[test]
fn bands_tile_a_rect_and_take_at_most_their_bytes() {
    // a small canvas's band is all of it; a big one's holds a bounded number of rows
    assert_eq!(band_rows(1000, 1000), 1000);
    assert_eq!(band_rows(10000, 10000), 838);
    assert_eq!(band_rows(16384, 16384), 512);
    assert_eq!(band_rows(10000, 300), 300);
    for (w, h) in [(10000u32, 10000u32), (16384, 16384), (4096, 4096), (20, 9000), (7, 3), (1, 1)] {
        let rows = band_rows(w, h);
        assert!((1..=h).contains(&rows), "{w}x{h}: {rows} rows");
        assert!(u64::from(w) * u64::from(rows) * 4 <= BAND_BYTES, "{w}x{h}: {rows} rows");
    }
    // the bands cover a rect once, in order
    for (rect, rows) in [
        (IRect::new(3, 5, 40, 47), 10),
        (IRect::new(0, 0, 9, 9), 9),
        (IRect::new(2, 2, 6, 3), 4),
        (IRect::new(0, 0, 5, 100), 1),
    ] {
        let all: Vec<IRect> = bands(rect, rows).collect();
        assert_eq!(all.first().map(|b| b.y0), Some(rect.y0));
        assert_eq!(all.last().map(|b| b.y1), Some(rect.y1));
        assert!(all.windows(2).all(|pair| pair[0].y1 == pair[1].y0));
        assert!(all.iter().all(|b| (b.x0, b.x1) == (rect.x0, rect.x1) && (1..=rows).contains(&b.height())));
    }
    assert_eq!(bands(IRect::EMPTY, 8).count(), 0);
    assert_eq!(bands(IRect::new(0, 4, 10, 4), 8).count(), 0);
}

/// The canvas's band made `rows` high, as a canvas of more rows than its bytes allow has it.
fn with_band_rows(canvas: &mut Canvas, rows: u32) {
    canvas.band = OnDemand::new("band", canvas.width, rows, LAYER_FORMAT);
    canvas.band_rows = rows;
}

/// A 70 x 53 canvas with a soft base laid on it and then a stroke of `style` across the base: the
/// layer before the stroke and after, and the canvas, its bands `rows` high (the default: the
/// canvas's, all of it in one).
fn stroke_over_a_base(gpu: &Gpu, rows: Option<u32>, style: StrokeStyle) -> (Vec<u8>, Vec<u8>, Canvas) {
    let mut doc = Document::new(70, 53);
    let mut canvas = Canvas::new(gpu, &doc).unwrap();
    if let Some(rows) = rows {
        with_band_rows(&mut canvas, rows);
    }
    let id = doc.current();
    let base = StrokeStyle { hardness: 0.3, ..StrokeStyle::new(StrokeTool::Paint, [0.9, 0.6, 0.1], 0.8) };
    canvas.begin_stroke(id, base);
    canvas.add_stamps(&[
        Stamp::round(Vec2::new(18.0, 14.0), 12.0, 0.6),
        Stamp::round(Vec2::new(45.0, 36.0), 14.0, 0.5),
        Stamp::round(Vec2::new(30.0, 25.0), 9.0, 0.9),
    ]);
    canvas.end_stroke();
    canvas.render(gpu, &mut doc, None);
    let before = canvas.read_layer(gpu, id).unwrap();
    canvas.begin_stroke(id, style);
    let along: Vec<Stamp> = (0..36)
        .map(|i| Stamp::round(Vec2::new(5.0 + i as f32 * 1.7, 4.0 + i as f32 * 1.3), 6.0 + (i % 3) as f32, 0.45))
        .collect();
    canvas.add_stamps(&along);
    canvas.end_stroke();
    canvas.render(gpu, &mut doc, None);
    gpu.flush();
    assert_eq!(gpu.errors(), 0);
    let after = canvas.read_layer(gpu, id).unwrap();
    (before, after, canvas)
}

#[test]
fn a_stroke_laid_band_by_band_matches_one_laid_whole() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let soft = StrokeStyle { hardness: 0.2, ..StrokeStyle::new(StrokeTool::Paint, [0.1, 0.3, 0.9], 0.9) };
    // each kind the commit lays through the band texture; the second reads the canvas's grain,
    // which is fixed to the canvas, so it shows a band drawn from the wrong place
    let styles = [
        ("burnt edges", StrokeStyle { burnt_edges: 0.8, ..soft }),
        (
            "burnt edges on a canvas grain",
            StrokeStyle { burnt_edges: 0.8, grain: Some(0), grain_scale: 7.0, grain_depth: 0.7, ..soft },
        ),
        ("alpha lock", StrokeStyle { preserve_alpha: true, ..soft }),
        ("a blend mode", StrokeStyle { blend: 1, ..soft }),
        ("another blend mode", StrokeStyle { blend: 26, ..soft }),
        ("luminance blending", StrokeStyle { luminance: true, ..soft }),
    ];
    for (what, style) in styles {
        let (before, whole, _) = stroke_over_a_base(&gpu, None, style);
        assert_ne!(before, whole, "{what}: the stroke changed nothing");
        for rows in [1, 4, 7, 30, 53] {
            let (_, banded, canvas) = stroke_over_a_base(&gpu, Some(rows), style);
            let differences = whole.iter().zip(&banded).filter(|(a, b)| a != b).count();
            assert_eq!(differences, 0, "{what}, bands of {rows} rows");
            // no texture of a layer's size was made for it, only the band's
            assert!(canvas.scratch.made().is_none(), "{what}: a scratch texture was made");
            let band = canvas.band.made().expect("a band texture");
            assert_eq!((band.width(), band.height()), (70, rows), "{what}");
        }
    }
}

#[test]
fn a_stroke_in_hundreds_of_bands_has_a_uniform_for_each() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let mut doc = Document::new(40, 600);
    let mut canvas = Canvas::new(&gpu, &doc).unwrap();
    // the uniform buffer starts with room for 64 draws
    with_band_rows(&mut canvas, 1);
    let id = doc.current();
    let style =
        StrokeStyle { burnt_edges: 0.5, hardness: 0.3, ..StrokeStyle::new(StrokeTool::Paint, [0.3, 0.6, 0.2], 1.0) };
    canvas.begin_stroke(id, style);
    canvas.add_stamps(&[Stamp::round(Vec2::new(20.0, 300.0), 400.0, 0.8)]);
    canvas.end_stroke();
    canvas.render(&gpu, &mut doc, None);
    gpu.flush();
    assert_eq!(gpu.errors(), 0);
    assert!(canvas.read_layer(&gpu, id).unwrap().chunks_exact(4).any(|p| p[3] != 0));
}

#[test]
fn undo_and_redo_through_bands_put_the_pixels_back_exactly() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    for rows in [1, 3, 8, 53] {
        let mut doc = Document::new(70, 53);
        let mut canvas = Canvas::new(&gpu, &doc).unwrap();
        with_band_rows(&mut canvas, rows);
        let id = doc.current();
        canvas.render(&gpu, &mut doc, None);
        let mut states = vec![canvas.read_layer(&gpu, id).unwrap()];
        // three strokes, a step each: a small one, a wide one, and one over the whole canvas (its
        // step the whole layer's)
        for (i, (at, radius)) in
            [(Vec2::new(20.0, 18.0), 7.0), (Vec2::new(40.0, 30.0), 19.0), (Vec2::new(35.0, 26.0), 90.0)]
                .into_iter()
                .enumerate()
        {
            let colour = [0.2 + 0.3 * i as f32, 0.5, 0.8 - 0.3 * i as f32];
            canvas.begin_stroke(id, StrokeStyle { hardness: 0.4, ..StrokeStyle::new(StrokeTool::Paint, colour, 0.7) });
            canvas.add_stamps(&[Stamp::round(at, radius, 0.8)]);
            canvas.end_stroke();
            canvas.render(&gpu, &mut doc, None);
            states.push(canvas.read_layer(&gpu, id).unwrap());
        }
        for pair in states.windows(2) {
            assert_ne!(pair[0], pair[1], "a stroke changed nothing");
        }
        for i in (0..3).rev() {
            canvas.undo();
            canvas.render(&gpu, &mut doc, None);
            assert_eq!(canvas.read_layer(&gpu, id).unwrap(), states[i], "undo to {i}, bands of {rows} rows");
        }
        for (i, state) in states.iter().enumerate().skip(1) {
            canvas.redo();
            canvas.render(&gpu, &mut doc, None);
            assert_eq!(canvas.read_layer(&gpu, id).unwrap(), *state, "redo to {i}, bands of {rows} rows");
        }
        // swapped through the band, not through a copy of the layer
        assert!(canvas.scratch.made().is_none(), "bands of {rows} rows: a scratch texture was made");
        assert_eq!(canvas.band.made().map(|b| b.height()), Some(rows));
        assert_eq!(gpu.errors(), 0);
    }
}

#[test]
fn a_second_laid_over_a_long_stroke_keeps_only_a_part_of_the_first_aside() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let draw = |part_bytes: u64| {
        // a canvas the stroke's window (and a backup of all its bounds) take a part of
        let mut doc = Document::new(2048, 1536);
        let mut canvas = Canvas::new(&gpu, &doc).unwrap();
        canvas.second_part_bytes = part_bytes;
        let id = doc.current();
        let style = StrokeStyle { hardness: 0.5, ..StrokeStyle::new(StrokeTool::Paint, [0.4, 0.2, 0.8], 0.7) };
        canvas.begin_dual_stroke(id, style, SecondStroke { style, mode: 1, threshold: -1.0 });
        // a diagonal stroke across most of the canvas: its bounds are far larger than its paint
        let along: Vec<Stamp> = (0..45)
            .map(|i| Stamp::round(Vec2::new(60.0 + i as f32 * 15.0, 70.0 + i as f32 * 12.0), 18.0, 0.8))
            .collect();
        canvas.add_second_stamps(&along);
        canvas.add_stamps(&along);
        canvas.render(&gpu, &mut doc, None);
        canvas.end_stroke();
        canvas.render(&gpu, &mut doc, None);
        gpu.flush();
        assert_eq!(gpu.errors(), 0);
        let committed = canvas.read_layer(&gpu, id).unwrap();
        assert!(committed.chunks_exact(4).any(|p| p[3] != 0));
        assert!(!canvas.second_stroke.direct);
        let backup = canvas.second_stroke.backup.made().expect("a backup");
        ((backup.width(), backup.height()), committed)
    };
    // the first stroke's pixels under the bounds, all at once (about 700 x 550)...
    let (whole, expected) = draw(u64::MAX);
    assert!(whole.1 > 400, "{whole:?}");
    // ... or ten rows at a time: the same pixels, a backup of ten rows
    let (parts, actual) = draw(768 * 8 * 10);
    assert_eq!(parts.1, 10, "{parts:?}");
    assert!(parts.0 >= 600, "{parts:?}");
    assert_eq!(expected.iter().zip(&actual).filter(|(a, b)| a != b).count(), 0);
}

#[test]
fn a_smudge_window_is_cut_to_the_bound_however_much_a_device_could_hold() {
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let device = &gpu.device;
    // as big as a device allows, or the bound if that is more: never past the bound (a phone's GPU
    // may allow a buffer of gigabytes, which a window was made as big as)
    assert!(Canvas::smudge_most_for(device) <= 32 << 20);
    assert_eq!(Canvas::smudge_most_for(device), Canvas::smudge_room_for(device).min(32 << 20));
    let doc = Document::new(640, 480);
    assert_eq!(Canvas::new(&gpu, &doc).unwrap().smudge_most, Canvas::smudge_most_for(device));
}

// What the log is told, for when the system ends the app for want of memory (Help → Share log).

/// The log's lines, as this test process gets them.
static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Told;

impl log::Log for Told {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        TOLD.lock().unwrap_or_else(PoisonError::into_inner).push(record.args().to_string());
    }

    fn flush(&self) {}
}

/// Has the log's lines kept, from here on.
fn keep_log() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        log::set_logger(&Told).expect("no other logger is set in these tests");
        log::set_max_level(log::LevelFilter::Info);
    });
}

/// The lines told so far that hold `text`.
fn told(text: &str) -> Vec<String> {
    TOLD.lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|l| l.contains(text)).cloned().collect()
}

#[test]
fn a_big_allocation_is_told_to_the_log_and_a_small_one_is_not() {
    keep_log();
    note_allocation("texture", "breadcrumb big one", 381 << 20);
    note_allocation("buffer", "breadcrumb small one", 8 << 20);
    note_allocation("buffer", "breadcrumb the least told", NOTED_BYTES);
    note_allocation("buffer", "breadcrumb just under", NOTED_BYTES - 1);
    assert_eq!(told("breadcrumb big one"), ["GPU memory: making texture \"breadcrumb big one\" of 381 MiB"]);
    assert!(told("breadcrumb small one").is_empty());
    assert_eq!(told("breadcrumb the least told").len(), 1);
    assert!(told("breadcrumb just under").is_empty());
}

#[test]
fn only_the_strokes_that_take_the_most_memory_on_big_canvases_are_told() {
    let plain = StrokeStyle::new(StrokeTool::Paint, [0.1, 0.2, 0.3], 1.0);
    // a plain stroke, or any on a canvas under 4096 x 4096, is not
    assert!(stroke_kind(10000, 10000, &plain, false).is_none());
    assert!(stroke_kind(4095, 4096, &wet_style(), true).is_none());
    assert!(stroke_kind(1024, 1024, &wet_style(), true).is_none());
    assert!(stroke_kind(4096, 4096, &wet_style(), false).is_some());
    let (wet, wet_words) = stroke_kind(10000, 10000, &wet_style(), false).unwrap();
    let (dual, dual_words) = stroke_kind(10000, 10000, &plain, true).unwrap();
    let (grain, grain_words) = stroke_kind(10000, 10000, &StrokeStyle { grain: Some(2), ..plain }, false).unwrap();
    let (blend, _) = stroke_kind(10000, 10000, &StrokeStyle { blend: 3, ..plain }, false).unwrap();
    let (burnt, _) = stroke_kind(10000, 10000, &StrokeStyle { burnt_edges: 0.4, ..plain }, false).unwrap();
    let (locked, _) = stroke_kind(10000, 10000, &StrokeStyle { preserve_alpha: true, ..plain }, false).unwrap();
    assert_eq!(dual_words, "dual brush");
    assert_eq!(grain_words, "grain");
    assert!(wet_words.contains("in place"), "{wet_words}");
    // each kind a bit of its own, and together all of them
    let all = [wet, dual, grain, blend, burnt, locked];
    assert!(all.iter().all(|k| k.count_ones() == 1), "{all:?}");
    assert_eq!(all.iter().fold(0, |a, k| a | k), 0b11_1111);
    let (every, every_words) = stroke_kind(10000, 10000, &StrokeStyle { grain: Some(2), ..wet_style() }, true).unwrap();
    assert_eq!(every, wet | dual | grain);
    assert_eq!(every_words, format!("dual brush, {wet_words}, grain"));
}

#[test]
fn a_kind_of_stroke_is_told_when_it_changes_and_every_half_minute_else() {
    let last = Mutex::new(None);
    assert!(note_due(&last, 1), "the first");
    assert!(!note_due(&last, 1), "the same kind again at once");
    assert!(note_due(&last, 2), "another kind");
    assert!(!note_due(&last, 2));
    assert!(note_due(&last, 1), "back to the first kind");
    // the same kind half a minute after
    if let Some(long_ago) = std::time::Instant::now().checked_sub(NOTE_EVERY + std::time::Duration::from_secs(1)) {
        *last.lock().unwrap() = Some((1, long_ago));
        assert!(note_due(&last, 1));
        assert!(!note_due(&last, 1));
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn the_apps_memory_is_read_from_the_system() {
    // the test process holds at least some megabytes (and well under a terabyte)
    let mib = resident_mib().expect("/proc/self/status has the resident memory");
    assert!((1..1 << 20).contains(&mib), "{mib} MiB");
}

#[test]
fn a_heavy_stroke_on_a_big_canvas_leaves_its_breadcrumbs_in_the_log() {
    keep_log();
    let gpu = Gpu::headless().expect("a GPU is required for this regression test");
    let mut doc = Document::new(4096, 4096);
    let mut canvas = Canvas::new(&gpu, &doc).unwrap();
    // a kind of stroke no other test lays (the log is told once for a kind in half a minute)
    let style = StrokeStyle { grain: Some(1), blend: 3, burnt_edges: 0.2, preserve_alpha: true, ..wet_style() };
    let words = "paint laid in place (wet or smudge), grain, blend mode, burnt edges, locked layer";
    canvas.begin_stroke(doc.current(), style);
    canvas.add_stamps(&stamps(5, false));
    canvas.end_stroke();
    let begun = told(&format!("a stroke begins on a 4096 x 4096 canvas of 1 layers: {words}; its textures take "));
    assert_eq!(begun.len(), 1, "{begun:?}");
    // the textures taken: the stroke (8 bytes a pixel), the composite and the layer (4 each) at least
    let held: u64 = begun[0].split("textures take ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!(held >= (4096 * 4096 * 16) >> 20, "{held} MiB in {}", begun[0]);
    let ended = told(&format!("a stroke ends ({words}), reaching "));
    assert_eq!(ended.len(), 1, "{ended:?}");
    #[cfg(any(target_os = "linux", target_os = "android"))]
    assert!(begun[0].contains(" MiB, the app ") && ended[0].contains(" MiB, the app "), "{begun:?} {ended:?}");
    // the stroke measured, as when it is only found where it reaches, is not told
    canvas.measure(true);
    canvas.begin_stroke(doc.current(), StrokeStyle { grain: Some(1), blend: 3, burnt_edges: 0.2, ..wet_style() });
    canvas.end_stroke();
    canvas.measure(false);
    assert!(told("a stroke begins on a 4096 x 4096 canvas of 1 layers: paint laid in place (wet or smudge), grain, blend mode, burnt edges; ").is_empty());
    // and the stroke still goes on to be drawn
    canvas.render(&gpu, &mut doc, None);
    gpu.flush();
    assert_eq!(gpu.errors(), 0);
}
