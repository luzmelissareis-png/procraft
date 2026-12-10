//! What one pen stroke costs as the canvas grows: the calls that begin, add to and end it, the frame
//! drawn while it goes, the first frame after the pen lifts, an idle frame, undo and redo. A
//! measurement, not a check (so it is ignored unless asked for):
//! `cargo test -p procraft-gpu --test stroke_cost -- --ignored --nocapture --test-threads=1`
//! (`COST_SIDES=1024,2048,4096` picks the canvases). Times are wall-clock on whatever GPU the
//! machine has (a software renderer on a computer without one), so on that only how they GROW with
//! the canvas means anything; on a device they are its own.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::time::Instant;

use procraft_engine::document::Document;
use procraft_engine::geom::Vec2;
use procraft_engine::stroke::Stamp;
use procraft_gpu::{Canvas, Gpu, StrokeStyle, StrokeTool, wgpu};

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

#[test]
#[ignore = "a measurement, not a check: see the top of this file"]
fn stroke_cost_by_canvas_size() {
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            println!("SKIPPED: no GPU here: {e}");
            return;
        }
    };
    for a in Gpu::adapters(wgpu::Backends::all()) {
        println!("adapter: {} ({:?}, {:?})", a.name, a.backend, a.device_type);
    }
    let sides: Vec<u32> = std::env::var("COST_SIDES")
        .map(|v| v.split(',').filter_map(|n| n.parse().ok()).collect())
        .unwrap_or_else(|_| vec![1024, 2048, 4096]);
    println!(
        "side | new | begin | add(avg) | 1st frame of stroke | frame during(avg of rest) | end | 1st frame after | 2nd frame after | idle frame(avg of 5) | undo | redo   (ms)"
    );
    for side in sides {
        let mut doc = Document::new(side, side);
        let t = Instant::now();
        let mut canvas = Canvas::new(&gpu, &doc).unwrap();
        gpu.flush();
        let new = ms(t);
        // a first stroke and frame, so pipelines and caches are warm
        canvas.begin_stroke(doc.current(), StrokeStyle::new(StrokeTool::Paint, [0.1, 0.2, 0.3], 1.0));
        canvas.add_stamps(&[Stamp::round(Vec2::new(100.0, 100.0), 60.0, 1.0)]);
        canvas.end_stroke();
        canvas.render(&gpu, &mut doc, None);
        gpu.flush();

        let t = Instant::now();
        canvas.begin_stroke(doc.current(), StrokeStyle::new(StrokeTool::Paint, [0.2, 0.4, 0.1], 1.0));
        gpu.flush();
        let begin = ms(t);
        let (mut add, mut frame, mut first) = (0.0, 0.0, 0.0);
        for k in 0..40u32 {
            let stamps: Vec<Stamp> = (0..6)
                .map(|i| {
                    let x = 150.0 + (k * 6 + i) as f32 * 4.0;
                    let y = 300.0 + 40.0 * (x * 0.01).sin();
                    Stamp::round(Vec2::new(x, y), 60.0, 1.0)
                })
                .collect();
            let t = Instant::now();
            canvas.add_stamps(&stamps);
            add += ms(t);
            let t = Instant::now();
            canvas.render(&gpu, &mut doc, None);
            gpu.flush();
            let took = ms(t);
            if k == 0 {
                first = took;
            } else {
                frame += took;
            }
        }
        let t = Instant::now();
        canvas.end_stroke();
        gpu.flush();
        let end = ms(t);
        let t = Instant::now();
        canvas.render(&gpu, &mut doc, None);
        gpu.flush();
        let after = ms(t);
        let t = Instant::now();
        canvas.render(&gpu, &mut doc, None);
        gpu.flush();
        let after2 = ms(t);
        let t = Instant::now();
        for _ in 0..5 {
            canvas.render(&gpu, &mut doc, None);
            gpu.flush();
        }
        let idle = ms(t) / 5.0;
        let t = Instant::now();
        canvas.undo();
        canvas.render(&gpu, &mut doc, None);
        gpu.flush();
        let undo = ms(t);
        let t = Instant::now();
        canvas.redo();
        canvas.render(&gpu, &mut doc, None);
        gpu.flush();
        let redo = ms(t);
        println!(
            "{side:>5} | {new:7.1} | {begin:6.1} | {:6.2} | {first:6.1} | {:7.1} | {end:6.1} | {after:6.1} | {after2:6.1} | {idle:6.1} | {undo:6.1} | {redo:6.1}",
            add / 40.0,
            frame / 39.0
        );
    }
}
