//! Manual byte comparison against the unmodified renderer; run in both checkouts with PIXEL_DUMP.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
use procraft_engine::{brush::Rendering, document::Document, geom::Vec2, stroke::Stamp};
use procraft_gpu::{Canvas, Gpu, SecondStroke, StrokeStyle, StrokeTool};

#[test]
#[ignore]
fn dump_memory_fix_reference() {
    let out = std::path::PathBuf::from(std::env::var("PIXEL_DUMP").expect("set PIXEL_DUMP"));
    std::fs::create_dir_all(&out).unwrap();
    let gpu = Gpu::headless().expect("reference comparison requires a GPU");
    let wet = StrokeStyle {
        wet_pull: Some(0.8),
        load: 0.2,
        dilution: 0.4,
        grade: 0.3,
        ..StrokeStyle::new(StrokeTool::Paint, [0.8, 0.2, 0.1], 0.8)
    };
    for kind in 0..3 {
        for (rule, rendering) in
            [Rendering::BuildUp, Rendering::Strongest, Rendering::Gradual, Rendering::Capped].into_iter().enumerate()
        {
            let first = match kind {
                0 => StrokeStyle::new(StrokeTool::Paint, [0.8, 0.2, 0.1], 0.7),
                1 => StrokeStyle { laid_in_place: true, ..wet.dry() },
                _ => wet,
            };
            let mut doc = Document::new(768, 640);
            let mut canvas = Canvas::new(&gpu, &doc).unwrap();
            let id = doc.current();
            let selection: Vec<u8> = (0..768 * 640).map(|i| if i % 768 < 525 { 255 } else { 90 }).collect();
            canvas.set_selection(&gpu, Some(&selection));
            canvas.begin_dual_stroke(
                id,
                first,
                SecondStroke {
                    style: StrokeStyle { rendering, grain: Some(0), grain_depth: 0.4, ..first.as_second() },
                    mode: [0, 1, 26][kind],
                    threshold: if kind == 1 { 0.3 } else { -1.0 },
                },
            );
            let mut primary = Vec::new();
            let mut secondary = Vec::new();
            // Off-canvas and fractional rotated stamps exercise window bounds as well as growth.
            for (i, (x, y)) in [(550.25, 350.5), (495.5, 255.25), (735.5, 610.25), (-4.25, 2.5)].into_iter().enumerate()
            {
                let stamp = Stamp {
                    time_ms: i as f64 * 20.0,
                    angle: 0.7,
                    roundness: 0.6,
                    ..Stamp::round(Vec2::new(x, y), 28.0, 0.55)
                };
                let second = Stamp { center: stamp.center + Vec2::new(8.0, 4.0), ..stamp };
                primary.push(stamp);
                secondary.push(second);
                canvas.add_second_stamps(&[second]);
                canvas.add_stamps(&[stamp]);
                canvas.render(&gpu, &mut doc, None);
                std::fs::write(
                    out.join(format!("dual-{kind}-{rule}-live-{i}.rgba")),
                    canvas.read_composite(&gpu).unwrap(),
                )
                .unwrap();
            }
            canvas.replace_second_stamps(&secondary);
            canvas.replace_stamps(&primary);
            canvas.end_stroke();
            canvas.render(&gpu, &mut doc, None);
            std::fs::write(out.join(format!("dual-{kind}-{rule}-commit.rgba")), canvas.read_layer(&gpu, id).unwrap())
                .unwrap();
            assert_eq!(gpu.errors(), 0);
        }
    }
    for same_frame in [false, true] {
        let mut doc = Document::new(64, 64);
        let mut canvas = Canvas::new(&gpu, &doc).unwrap();
        let id = doc.current();
        canvas.begin_stroke(id, wet);
        let stamps: Vec<_> = (0..6000)
            .map(|i| Stamp {
                time_ms: if same_frame { 0.0 } else { i as f64 * 20.0 },
                distance: i as f32 * 0.1,
                ..Stamp::round(Vec2::new(8.0 + (i % 48) as f32, 16.0 + (i % 29) as f32), 1.0, 0.4)
            })
            .collect();
        canvas.add_stamps(&stamps);
        canvas.end_stroke();
        canvas.render(&gpu, &mut doc, None);
        std::fs::write(out.join(format!("wet-{same_frame}.rgba")), canvas.read_layer(&gpu, id).unwrap()).unwrap();
        assert_eq!(gpu.errors(), 0);
    }
}
