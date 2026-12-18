//! The latency probe: how long the canvas takes to show a touch.
//!
//! Each stroke leaves one line in the app's log (Help → Share log), starting `latency #`, that says
//! how long every stage took, counted from the touch's own time (the input event's, on the clock
//! the system stamps them with) to the end of the frame that showed it:
//!
//! - `arrive`: an event's time to the moment the core was handed it (the system's delivery, then the
//!   app's own thread and what it does before the core), per input batch;
//! - `begin`: what the stroke's start took in the core, and how much of that was waiting for the
//!   canvas (`lock`: the render thread holds it while it draws a frame);
//! - `ink`: how many input batches came before the stroke first drew a stamp (a brush's smoothing or
//!   start taper can hold it back), and how long after the touch the input that made it was;
//! - `shown`: the touch to the end of the first frame drawn after the stroke began (`first frame`),
//!   and after its first stamp was queued (`first ink`): the display's own refresh, one frame (about
//!   8 ms at 120 Hz), is still to come;
//! - `age`: while drawing, for each frame, the newest input it shows to the end of that frame (the
//!   gap between the finger and the stroke's tip, in time), with how long the frame took to draw
//!   (`draw`), to get the surface's next image (`acquire`) and to present (`present`), and the time
//!   between frames (`interval`).
//!
//! - `render`: where the frames' CPU time went, per frame and as median/90th percentile/most over the
//!   stroke: laying the stamps (`stamps`), ending the stroke on its layer (`commit`), every other op
//!   (`other`, with what comes after the ops), recompositing (`composite`), drawing to the window
//!   (`display`), sending the commands to the GPU (`submit`), and what the frame did besides rendering
//!   the canvas (`outside`); then the stroke's slowest frame, divided the same way. A frame that held
//!   the canvas long (`a frame held the canvas`) says it too.
//! - `lift`: what the end of the stroke took on the app's own thread (the canvas is held meanwhile,
//!   so a frame or the next touch can wait for it): laying the last samples, closing the stroke (making
//!   its final stamps, laying them and ending it on the canvas, with how many stamps were laid again),
//!   and the rest.
//!
//! Times are in milliseconds, each series as median/90th percentile/most.

// the frame loop that feeds it runs only where the app has a window of its own to draw (not on every host)
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Whether strokes are measured: always in the app; in the tests (many run at once, and the probe
/// is one for the process) only when `PROCRAFT_LATENCY_PROBE` is set, for a run that looks at it alone.
pub(crate) fn on() -> bool {
    #[cfg(not(test))]
    {
        true
    }
    #[cfg(test)]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("PROCRAFT_LATENCY_PROBE").is_some())
    }
}

/// The most of a series that is kept (a long stroke's first part).
const MOST_KEPT: usize = 4096;

/// How long a stroke's line is held back, at most, for the lift to add its times: frames go on
/// (and log the lines) while the lift still works, which it can for a while (it waits for the
/// frame being drawn, then closes the stroke).
const LIFT_WAIT: Duration = Duration::from_millis(2000);

/// Milliseconds on the clock the system stamps input events with (`MotionEvent.getEventTime`, which
/// is `SystemClock.uptimeMillis`: the monotonic clock).
#[allow(unsafe_code)]
pub(crate) fn uptime_ms() -> f64 {
    #[cfg(unix)]
    {
        let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `at` is a valid timespec for the call to fill in.
        if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut at) } == 0 {
            return at.tv_sec as f64 * 1000.0 + at.tv_nsec as f64 / 1.0e6;
        }
    }
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// A series of times, milliseconds.
#[derive(Default)]
pub(crate) struct Series(Vec<f32>);

impl Series {
    pub(crate) fn add(&mut self, ms: f32) {
        if ms.is_finite() && self.0.len() < MOST_KEPT {
            self.0.push(ms);
        }
    }

    /// `median/90th percentile/most`, or `-` for none.
    pub(crate) fn summary(&mut self) -> String {
        if self.0.is_empty() {
            return "-".to_owned();
        }
        self.0.sort_by(f32::total_cmp);
        let last = self.0.len() - 1;
        let at = |q: f32| self.0.get((last as f32 * q).round() as usize).copied().unwrap_or(0.0);
        format!("{:.1}/{:.1}/{:.1}", at(0.5), at(0.9), self.0.get(last).copied().unwrap_or(0.0))
    }
}

/// How the CPU's time in the frames' renders divided (see [`procraft_gpu::RenderTimes`]).
#[derive(Default)]
struct Phases {
    prep: Series,
    stamps: Series,
    commit: Series,
    other: Series,
    composite: Series,
    display: Series,
    submit: Series,
    /// What a frame took beyond the canvas's render (the view's motion, the selection, the rest).
    outside: Series,
    /// The slowest frame: how long it drew, and how its render divided.
    slowest: Option<(f32, procraft_gpu::RenderTimes)>,
}

impl Phases {
    fn add(&mut self, draw: f32, r: procraft_gpu::RenderTimes) {
        self.prep.add(r.prep);
        self.stamps.add(r.stamps);
        self.commit.add(r.commit);
        self.other.add(r.other + r.after);
        self.composite.add(r.composite);
        self.display.add(r.display);
        self.submit.add(r.submit);
        self.outside.add((draw - r.total).max(0.0));
        if self.slowest.is_none_or(|(ms, _)| draw > ms) {
            self.slowest = Some((draw, r));
        }
    }

    /// The line's part for the frames' renders.
    fn summary(&mut self) -> String {
        let Some((draw, r)) = self.slowest else { return "render -".to_owned() };
        format!(
            "render ms: prep {} stamps {} commit {} other {} composite {} display {} submit {} outside {} | slowest frame {draw:.1} ms: {}",
            self.prep.summary(),
            self.stamps.summary(),
            self.commit.summary(),
            self.other.summary(),
            self.composite.summary(),
            self.display.summary(),
            self.submit.summary(),
            self.outside.summary(),
            divided(&r, draw)
        )
    }
}

/// How a frame's render divided, for the log (`draw` the frame's whole time in milliseconds).
pub(crate) fn divided(r: &procraft_gpu::RenderTimes, draw: f32) -> String {
    format!(
        "prep {:.1}, {} stamps {:.1}, commit {:.1}{}, {} ops {:.1}, after {:.1}, composite {:.1}, display {:.1}, submit {:.1}, \
         the whole render {:.1}, outside it {:.1} ms",
        r.prep,
        r.stamp_count,
        r.stamps,
        r.commit,
        if r.committed { " (a stroke ended)" } else { "" },
        r.ops,
        r.other,
        r.after,
        r.composite,
        r.display,
        r.submit,
        r.total,
        (draw - r.total).max(0.0)
    )
}

/// The stroke being measured.
struct Stroke {
    number: u64,
    /// What it paints with and on (the line's start).
    what: String,
    /// The first input's own time.
    down_event: f64,
    /// When the core was handed the first input, and when its start was done (the first stamps queued).
    handed: f64,
    queued: f64,
    begin_work: f32,
    begin_lock: f32,
    /// Input batches handed over before the first stamp (0: it came with the first), the time of the
    /// input that made it, and when it was queued.
    ink_after: Option<u32>,
    ink_event: f64,
    ink_queued: f64,
    /// When the first frame drawn after the start, and after the first stamp, was done.
    first_shown: Option<f64>,
    ink_shown: Option<f64>,
    batches: u32,
    samples: u32,
    arrive: Series,
    lock: Series,
    work: Series,
    frames: u32,
    age: Series,
    draw: Series,
    acquire: Series,
    present: Series,
    interval: Series,
    phases: Phases,
}

/// What the render thread tells of a frame it drew.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    /// The newest input's own time among what the frame shows (0: none yet).
    pub newest: f64,
    /// When the frame's drawing began (on the uptime clock).
    pub started: f64,
    pub acquire: Duration,
    pub draw: Duration,
    pub present: Duration,
    /// Since the frame before began to be presented.
    pub interval: Option<f32>,
    /// How the canvas's render divided the CPU's time.
    pub render: procraft_gpu::RenderTimes,
}

struct Probe {
    stroke: Option<Stroke>,
    count: u64,
    /// The newest input's own time handed to the open stroke.
    newest: f64,
    /// Lines made and not logged yet (logged by the render thread, off the app's own).
    lines: Vec<String>,
    /// Whether the last line was made by the lift being handled now (so the lift's own times can
    /// be added to it), and since when: it isn't logged before the lift adds them, within [`LIFT_WAIT`].
    fresh: bool,
    made: Option<Instant>,
    /// How the lift's laying of the stroke went, until the lift adds it to the line.
    lay: Option<Lay>,
}

/// What laying a stroke's stamps at its end took.
#[derive(Clone, Copy)]
struct Lay {
    /// Making the final stamps of the whole stroke.
    finish: f32,
    /// Putting them on the canvas (`again`: all of them, the stroke's layer drawn anew; otherwise
    /// only the ones the end added).
    placing: f32,
    /// Ending the stroke on the canvas (the step made).
    ending: f32,
    stamps: usize,
    again: bool,
}

impl Probe {
    const NEW: Probe =
        Probe { stroke: None, count: 0, newest: 0.0, lines: Vec::new(), fresh: false, made: None, lay: None };

    #[allow(clippy::too_many_arguments)]
    fn began(&mut self, what: String, down_event: f64, handed: f64, queued: f64, lock: f32, work: f32, inked: bool, samples: usize) {
        self.count += 1;
        self.newest = down_event;
        self.fresh = false;
        self.lay = None;
        self.stroke = Some(Stroke {
            number: self.count,
            what,
            down_event,
            handed,
            queued,
            begin_work: work,
            begin_lock: lock,
            ink_after: inked.then_some(0),
            ink_event: down_event,
            ink_queued: queued,
            first_shown: None,
            ink_shown: None,
            batches: 1,
            samples: samples as u32,
            arrive: Series(vec![(handed - down_event) as f32]),
            lock: Series::default(),
            work: Series::default(),
            frames: 0,
            age: Series::default(),
            draw: Series::default(),
            acquire: Series::default(),
            present: Series::default(),
            interval: Series::default(),
            phases: Phases::default(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn input(&mut self, newest: f64, handed: f64, queued: f64, lock: f32, work: f32, inked: bool, samples: usize) {
        let Some(s) = self.stroke.as_mut() else { return };
        self.newest = newest;
        s.batches += 1;
        s.samples += samples as u32;
        s.arrive.add((handed - newest) as f32);
        s.lock.add(lock);
        s.work.add(work);
        if inked && s.ink_after.is_none() {
            s.ink_after = Some(s.batches - 1);
            s.ink_event = newest;
            s.ink_queued = queued;
        }
    }

    fn frame(&mut self, f: Frame, shown: f64) {
        let Some(s) = self.stroke.as_mut() else { return };
        // only a frame that began after the start (its stamps) can show the touch
        if f.started < s.queued {
            return;
        }
        if s.first_shown.is_none() {
            s.first_shown = Some(shown);
        }
        if s.ink_shown.is_none() && s.ink_after.is_some() && f.started >= s.ink_queued {
            s.ink_shown = Some(shown);
        }
        s.frames += 1;
        if f.newest > 0.0 {
            s.age.add((shown - f.newest) as f32);
        }
        s.draw.add(f.draw.as_secs_f32() * 1000.0);
        s.phases.add(f.draw.as_secs_f32() * 1000.0, f.render);
        s.acquire.add(f.acquire.as_secs_f32() * 1000.0);
        s.present.add(f.present.as_secs_f32() * 1000.0);
        if let Some(ms) = f.interval {
            s.interval.add(ms);
        }
    }

    /// Adds what the lift took to the line the lift made (times in ms: the last samples laid, the
    /// stroke closed, what came after).
    fn lifted(&mut self, last_samples: f32, closing: f32, after: f32) {
        let lay = self.lay.take();
        if !self.fresh {
            return;
        }
        self.fresh = false;
        let Some(line) = self.lines.last_mut() else { return };
        line.push_str(&format!(" | lift: last samples {last_samples:.1}, closing {closing:.1}, after {after:.1} ms"));
        if let Some(l) = lay {
            line.push_str(&format!(
                " (making the {} stamps {:.1}, laying {} {:.1}, ending the stroke on the canvas {:.1} ms)",
                l.stamps,
                l.finish,
                if l.again { "all of them" } else { "only what the end added" },
                l.placing,
                l.ending
            ));
        }
    }

    /// The lines to log now: all that are made, but for the newest while the lift that made it is
    /// still at work and within [`LIFT_WAIT`] (frames go on meanwhile, and logged it without the
    /// lift's times, which are the part that says what the end of the stroke cost).
    fn take_ready(&mut self) -> Vec<String> {
        let waiting = self.fresh && self.made.is_some_and(|at| at.elapsed() < LIFT_WAIT);
        if waiting {
            let newest = self.lines.pop();
            let ready = std::mem::take(&mut self.lines);
            self.lines.extend(newest);
            ready
        } else {
            self.fresh = false;
            std::mem::take(&mut self.lines)
        }
    }

    /// The stroke's line, if one was open.
    fn ended(&mut self) -> Option<String> {
        let mut s = self.stroke.take()?;
        let since = |at: Option<f64>| at.map_or_else(|| "-".to_owned(), |at| format!("{:.1}", at - s.down_event));
        let ink = match s.ink_after {
            Some(batches) => format!("after {batches} batches +{:.1} ms", s.ink_event - s.down_event),
            None => "none drawn".to_owned(),
        };
        let per = if s.batches > 0 { f64::from(s.samples) / f64::from(s.batches) } else { 0.0 };
        let render = s.phases.summary();
        Some(format!(
            "latency #{} {} | arrive {} ms (first {:.1}) | begin {:.1} ms (lock {:.1}) | ink {ink} | shown: first frame {} ms, first ink {} ms \
             | {} frames, age {} ms | draw {} acquire {} present {} interval {} ms | {render} | input work {} lock {} ms | {} batches, {:.1} samples each",
            s.number,
            s.what,
            s.arrive.summary(),
            s.handed - s.down_event,
            s.begin_work,
            s.begin_lock,
            since(s.first_shown),
            since(s.ink_shown),
            s.frames,
            s.age.summary(),
            s.draw.summary(),
            s.acquire.summary(),
            s.present.summary(),
            s.interval.summary(),
            s.work.summary(),
            s.lock.summary(),
            s.batches,
            per
        ))
    }
}

static PROBE: Mutex<Probe> = Mutex::new(Probe::NEW);

fn probe() -> MutexGuard<'static, Probe> {
    PROBE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A stroke began: `what` paints it, `first` is its first input, `started` is when the core was
/// handed it and `locked` how long that waited for the canvas, with `inked` if a stamp was drawn.
pub(crate) fn began(what: impl FnOnce() -> String, first: f64, started: Instant, handed: f64, locked: Duration, inked: bool, samples: usize) {
    if !on() {
        return;
    }
    let work = started.elapsed();
    probe().began(what(), first, handed, uptime_ms(), locked.as_secs_f32() * 1000.0, work.as_secs_f32() * 1000.0, inked, samples);
}

/// More input reached the open stroke (`newest` the latest sample's own time).
pub(crate) fn input(newest: f64, started: Instant, handed: f64, locked: Duration, inked: bool, samples: usize) {
    if !on() {
        return;
    }
    let work = started.elapsed();
    probe().input(newest, handed, uptime_ms(), locked.as_secs_f32() * 1000.0, work.as_secs_f32() * 1000.0, inked, samples);
}

/// The newest input's own time among what the open stroke has been handed (0: none).
pub(crate) fn newest_event() -> f64 {
    if !on() {
        return 0.0;
    }
    probe().newest
}

/// A frame was drawn and presented; the lines of strokes that ended go to the log from here, off
/// the app's own thread.
pub(crate) fn frame(f: Frame) {
    if !on() {
        return;
    }
    let shown = uptime_ms();
    let lines = {
        let mut p = probe();
        p.frame(f, shown);
        p.take_ready()
    };
    for line in lines {
        log::info!("{line}");
    }
}

/// The stroke lifted: its line is made now, and logged with the next frame.
pub(crate) fn ended() {
    if !on() {
        return;
    }
    let mut p = probe();
    p.fresh = false;
    if let Some(line) = p.ended() {
        // never more than a few waiting (frames go on while the app is away)
        if p.lines.len() < 8 {
            p.lines.push(line);
            p.fresh = true;
            p.made = Some(Instant::now());
        }
    }
}

/// How the lift laid the stroke's stamps: making the final ones, putting them on the canvas (`again`
/// if all of them, the stroke's layer drawn anew) and ending the stroke there.
pub(crate) fn laid(finish: Duration, placing: Duration, ending: Duration, stamps: usize, again: bool) {
    if !on() {
        return;
    }
    let ms = |d: Duration| d.as_secs_f32() * 1000.0;
    probe().lay = Some(Lay { finish: ms(finish), placing: ms(placing), ending: ms(ending), stamps, again });
}

/// The lift is done: what it took goes onto the line [`ended`] made for the stroke.
pub(crate) fn lifted(last_samples: Duration, closing: Duration, after: Duration) {
    if !on() {
        return;
    }
    let ms = |d: Duration| d.as_secs_f32() * 1000.0;
    probe().lifted(ms(last_samples), ms(closing), ms(after));
}

/// The lines made so far, taken (for a test that looks at them; the app's go to its log).
#[cfg(test)]
pub(crate) fn take_lines() -> Vec<String> {
    std::mem::take(&mut probe().lines)
}

/// The stroke was dropped (a second finger made it a gesture): nothing to say of it.
pub(crate) fn cancelled() {
    if !on() {
        return;
    }
    probe().stroke = None;
}

/// What a stroke paints with, for the line.
pub(crate) fn describe(brush: &procraft_engine::brush::Brush, pointer: &str, diameter: f32, canvas: (u32, u32)) -> String {
    format!(
        "\"{}\" {pointer} {:.0}px spacing {:.2} streamline {:.2} on {}x{}",
        brush.name, diameter, brush.spacing, brush.streamline, canvas.0, canvas.1
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(newest: f64, started: f64, draw_ms: u64) -> Frame {
        Frame {
            newest,
            started,
            acquire: Duration::from_millis(4),
            draw: Duration::from_millis(draw_ms),
            present: Duration::from_millis(1),
            interval: Some(8.3),
            render: procraft_gpu::RenderTimes::default(),
        }
    }

    #[test]
    fn the_clock_is_the_uptime_clock_and_goes_forward() {
        let (a, b) = (uptime_ms(), uptime_ms());
        assert!(a > 0.0 && b >= a, "{a} {b}");
    }

    #[test]
    fn a_stroke_that_inks_at_once_is_timed_from_the_touch_to_the_frame_that_showed_it() {
        let mut p = Probe::NEW;
        // touched at 1000, the core handed it at 1003, started by 1004
        p.began("\"Round\" Finger 30px spacing 0.08 streamline 0.02 on 2048x2048".into(), 1000.0, 1003.0, 1004.0, 0.1, 0.9, true, 1);
        // a frame that began before the start can't show it
        p.frame(frame(1000.0, 1003.5, 3), 1008.0);
        // the first to begin after does: drawn by 1010, shown (presented) by 1012
        p.frame(frame(1000.0, 1006.0, 3), 1012.0);
        p.input(1016.0, 1017.0, 1017.5, 0.0, 0.4, true, 2);
        p.frame(frame(1016.0, 1020.0, 5), 1026.0);
        let line = p.ended().expect("a line");
        assert!(line.starts_with("latency #1 \"Round\" Finger 30px"), "{line}");
        assert!(line.contains("ink after 0 batches +0.0 ms"), "{line}");
        assert!(line.contains("shown: first frame 12.0 ms, first ink 12.0 ms"), "{line}");
        assert!(line.contains("2 frames, age 10.0/10.0/10.0 ms") || line.contains("2 frames, age 12.0/12.0/12.0 ms"), "{line}");
        assert!(line.contains("2 batches, 1.5 samples each"), "{line}");
        // ended: nothing left to say
        assert!(p.ended().is_none());
    }

    #[test]
    fn a_brush_that_holds_its_first_stamp_back_shows_how_long_in_batches_and_time() {
        let mut p = Probe::NEW;
        p.began("\"Chalk\" Finger".into(), 2000.0, 2002.0, 2003.0, 0.0, 1.0, false, 1);
        p.input(2008.0, 2009.0, 2009.5, 0.0, 0.3, false, 1);
        p.input(2016.0, 2017.0, 2017.5, 0.0, 0.3, true, 2);
        p.frame(frame(2016.0, 2018.0, 3), 2024.0);
        let line = p.ended().expect("a line");
        assert!(line.contains("ink after 2 batches +16.0 ms"), "{line}");
        // the first frame to show the ink began after it was queued
        assert!(line.contains("first ink 24.0 ms"), "{line}");
        assert!(line.contains("first frame 24.0 ms"), "{line}");
    }

    #[test]
    fn a_lift_adds_its_times_to_its_own_strokes_line_and_to_no_other() {
        let mut p = Probe::NEW;
        p.began("x".into(), 1.0, 2.0, 3.0, 0.0, 0.0, true, 1);
        let line = p.ended().expect("a line");
        // the lift didn't make this line (it was never queued): nothing is added to what is there
        p.lines.push("older".into());
        p.lifted(1.0, 2.0, 3.0);
        assert_eq!(p.lines, vec!["older".to_owned()]);
        // the lift that made it adds its own
        p.lines.push(line);
        p.fresh = true;
        p.lay = Some(Lay { finish: 4.0, placing: 5.0, ending: 6.0, stamps: 123, again: true });
        p.lifted(1.0, 2.5, 0.5);
        let line = p.lines.last().unwrap();
        assert!(line.contains("| lift: last samples 1.0, closing 2.5, after 0.5 ms (making the 123 stamps 4.0, laying all of them 5.0, ending the stroke on the canvas 6.0 ms)"), "{line}");
        // and once
        p.lifted(9.0, 9.0, 9.0);
        assert_eq!(p.lines.last().unwrap().matches("| lift:").count(), 1);
    }

    #[test]
    fn a_line_waits_for_its_lift_before_it_is_logged() {
        let mut p = Probe::NEW;
        p.began("x".into(), 1.0, 2.0, 3.0, 0.0, 0.0, true, 1);
        // what `ended()` does: the line is made, and the lift that made it is yet to add its times
        let line = p.ended().expect("a line");
        p.lines.push(line);
        p.fresh = true;
        p.made = Some(Instant::now());
        // frames go on while the lift works: they leave its line
        assert!(p.take_ready().is_empty());
        assert!(p.take_ready().is_empty());
        assert_eq!(p.lines.len(), 1);
        // an older line that is already complete goes out, the newest still waits
        p.lines.insert(0, "older".to_owned());
        assert_eq!(p.take_ready(), vec!["older".to_owned()]);
        assert_eq!(p.lines.len(), 1);
        // the lift is done: its times are on the line, which goes out with the next frame
        p.lifted(1.0, 2.0, 3.0);
        let out = p.take_ready();
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("| lift: last samples 1.0, closing 2.0, after 3.0 ms"), "{}", out[0]);
        assert!(p.lines.is_empty());
        // a lift that never comes is not waited for forever
        p.lines.push("late".to_owned());
        p.fresh = true;
        p.made = Instant::now().checked_sub(LIFT_WAIT * 2);
        assert_eq!(p.take_ready(), vec!["late".to_owned()]);
        assert!(!p.fresh);
        // and what it adds then is not added to a line that is gone
        p.lifted(1.0, 1.0, 1.0);
        assert!(p.lines.is_empty());
    }

    #[test]
    fn the_strokes_line_says_where_its_frames_spent_their_time() {
        let mut p = Probe::NEW;
        p.began("x".into(), 1000.0, 1003.0, 1004.0, 0.0, 0.0, true, 1);
        let render = |stamps: f32, commit: f32, total: f32| procraft_gpu::RenderTimes {
            prep: 0.5,
            stamps,
            stamp_count: 40,
            commit,
            other: 0.25,
            ops: 3,
            after: 0.25,
            composite: 2.0,
            display: 3.0,
            submit: 4.0,
            total,
            committed: commit > 0.0,
        };
        let mut quick = frame(1000.0, 1006.0, 20);
        quick.render = render(5.0, 0.0, 15.0);
        p.frame(quick, 1030.0);
        // the slowest: a frame that drew 150 ms, 120 of them in the render's ending of a stroke
        let mut slow = frame(1000.0, 1040.0, 150);
        slow.render = render(5.0, 120.0, 135.0);
        p.frame(slow, 1200.0);
        let line = p.ended().expect("a line");
        assert!(line.contains("| render ms: prep "), "{line}");
        // (two frames: a series' middle is the upper one of two)
        assert!(line.contains("commit 120.0/120.0/120.0"), "{line}");
        assert!(line.contains("outside 15.0/15.0/15.0"), "{line}");
        assert!(
            line.contains(
                "| slowest frame 150.0 ms: prep 0.5, 40 stamps 5.0, commit 120.0 (a stroke ended), 3 ops 0.2"
            ),
            "{line}"
        );
        assert!(line.contains("the whole render 135.0, outside it 15.0 ms"), "{line}");
        // a stroke with no frame says so
        let mut q = Probe::NEW;
        q.began("y".into(), 1.0, 2.0, 3.0, 0.0, 0.0, true, 1);
        assert!(q.ended().expect("a line").contains("| render - |"));
    }

    #[test]
    fn a_stroke_that_never_inked_says_so_and_a_series_keeps_only_so_many() {
        let mut p = Probe::NEW;
        p.began("x".into(), 1.0, 2.0, 3.0, 0.0, 0.0, false, 1);
        for i in 0..(MOST_KEPT + 10) {
            p.input(1.0 + i as f64, 2.0 + i as f64, 3.0 + i as f64, 0.0, 0.0, false, 1);
        }
        let line = p.ended().expect("a line");
        assert!(line.contains("ink none drawn"), "{line}");
        let mut s = Series::default();
        for i in 0..(MOST_KEPT + 10) {
            s.add(i as f32);
        }
        assert_eq!(s.0.len(), MOST_KEPT);
        assert_eq!(Series::default().summary(), "-");
    }
}
