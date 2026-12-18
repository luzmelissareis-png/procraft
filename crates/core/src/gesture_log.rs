//! The gesture probe: how the canvas takes two fingers moving the view (pan, zoom, turn).
//!
//! Each gesture leaves one line in the app's log (Help → Share log), starting `gesture #`, that says
//! where its time went, so that a log shared after a hitch names its cause by itself:
//!
//! - `batches`: the touch's input as the core is handed it. `arrive` is the time from an event's own
//!   stamp to the core being handed it (the system's delivery, then the app's own thread and what it
//!   does before the core: a thread held up shows here), and `took` how long the core then took
//!   (waiting for the canvas included);
//! - `view steps`: the moves of the two fingers that moved the view; `shown` is the first one's own
//!   stamp to the end of the first frame that drew it (the delay that is seen when a turn begins),
//!   `age` the same for every step a frame drew;
//! - `frames`: the frames drawn while it went on, as median/90th percentile/most: the time between
//!   them (`interval`), how long each held the canvas (`draw`), got the surface's next image
//!   (`acquire`) and presented (`present`). `first frame` is the second finger's touch to the end of
//!   the first frame drawn after it. `render CPU` is where the CPU's time in the canvas's render went
//!   at its worst; `stopped` lists the frames that were not drawn for a while (how long, and `at +`
//!   how long after the gesture began);
//! - `waits`: how often something waited on the canvas (a lock the render thread, the autosave or a
//!   touch holds) while it went on, the longest of them with where it waited and what held it;
//! - the work around it: how long before it the last stroke ended, and what the autosave was doing.
//!
//! Times are in milliseconds, each series as median/90th percentile/most. A wait on the canvas of
//! 30 ms or more also has a line of its own (at most four a second).

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::latency::{Frame, Series, on, uptime_ms};

/// Frames not drawn for this long, while a gesture goes on, are named.
const STOPPED: Duration = Duration::from_millis(90);

/// The most stops and waits a line names.
const MOST_NAMED: usize = 6;

/// A gesture still open after this long without a touch is closed by the next frame (its fingers
/// were taken away in a way the touches didn't see).
const ABANDONED: Duration = Duration::from_secs(10);

/// The most lines held for the render thread to log.
const MOST_LINES: usize = 16;

/// A wait on the canvas shorter than this is not worth a mention.
pub(crate) const SLOW_WAIT: Duration = Duration::from_millis(30);

/// The worst of the CPU's time in the canvas's render, per phase.
#[derive(Default, Clone, Copy)]
struct Worst {
    prep: f32,
    stamps: f32,
    commit: f32,
    other: f32,
    composite: f32,
    display: f32,
    submit: f32,
    outside: f32,
}

impl Worst {
    fn add(&mut self, draw: f32, r: procraft_gpu::RenderTimes) {
        self.prep = self.prep.max(r.prep);
        self.stamps = self.stamps.max(r.stamps);
        self.commit = self.commit.max(r.commit);
        self.other = self.other.max(r.other + r.after);
        self.composite = self.composite.max(r.composite);
        self.display = self.display.max(r.display);
        self.submit = self.submit.max(r.submit);
        self.outside = self.outside.max((draw - r.total).max(0.0));
    }
}

/// A wait on the canvas that took long enough to be named.
struct Wait {
    /// How long after the gesture began.
    at: f32,
    ms: f32,
    /// Where it waited, and what held the canvas.
    place: String,
    holder: String,
}

/// What the autosave is doing, for the gestures around it.
#[derive(Clone, Copy)]
struct Autosave {
    running: Option<Instant>,
    /// The last save: when it ended, how long it held the canvas at most at once, and how long it all took.
    ended: Option<Instant>,
    held_ms: f32,
    total_ms: f32,
}

struct Gesture {
    number: u64,
    began: Instant,
    /// The second finger's touch on the uptime clock.
    began_ms: f64,
    canvas: (u32, u32),
    since_stroke: Option<u128>,
    autosave_at_start: String,
    last_touch: Instant,
    batches: u32,
    arrive: Series,
    took: Series,
    /// The view steps: how many, the first one's own stamp, and the newest a frame has drawn.
    steps: u32,
    first_step: Option<f64>,
    shown_step: f64,
    first_step_shown: Option<f32>,
    age: Series,
    frames: u32,
    interval: Series,
    draw: Series,
    acquire: Series,
    present: Series,
    worst: Worst,
    first_frame: Option<f32>,
    last_frame: Option<Instant>,
    stopped: Vec<(f32, f32)>,
    stops: u32,
    waits: Vec<Wait>,
    wait_count: u32,
    wait_total: f32,
    /// The memory the system had for apps at the gesture's start and end, bytes.
    memory_start: Option<u64>,
    memory_end: Option<u64>,
}

impl Gesture {
    fn new(number: u64, began_ms: f64, canvas: (u32, u32), since_stroke: Option<u128>, autosave: String) -> Gesture {
        Gesture {
            number,
            began: Instant::now(),
            began_ms,
            canvas,
            since_stroke,
            autosave_at_start: autosave,
            last_touch: Instant::now(),
            batches: 0,
            arrive: Series::default(),
            took: Series::default(),
            steps: 0,
            first_step: None,
            shown_step: 0.0,
            first_step_shown: None,
            age: Series::default(),
            frames: 0,
            interval: Series::default(),
            draw: Series::default(),
            acquire: Series::default(),
            present: Series::default(),
            worst: Worst::default(),
            first_frame: None,
            last_frame: None,
            stopped: Vec::new(),
            stops: 0,
            waits: Vec::new(),
            wait_count: 0,
            wait_total: 0.0,
            memory_start: None,
            memory_end: None,
        }
    }

    fn since(&self) -> f32 {
        ms(self.began.elapsed())
    }

    fn batch(&mut self, arrive: f32, took: Duration) {
        self.batches += 1;
        self.last_touch = Instant::now();
        self.arrive.add(arrive);
        self.took.add(ms(took));
    }

    /// The view moved by a step of the fingers whose newest input is stamped `event_ms`.
    fn stepped(&mut self, event_ms: f64) {
        self.steps += 1;
        if self.first_step.is_none() {
            self.first_step = Some(event_ms);
        }
    }

    /// A frame ended at `shown` (the uptime clock), at `now`; it began after the view had taken the
    /// steps up to the one stamped `moved` (0: none yet).
    fn frame(&mut self, f: &Frame, moved: f64, shown: f64, now: Instant) {
        self.frames += 1;
        self.draw.add(ms(f.draw));
        self.acquire.add(ms(f.acquire));
        self.present.add(ms(f.present));
        if let Some(i) = f.interval {
            self.interval.add(i);
        }
        self.worst.add(ms(f.draw), f.render);
        if self.first_frame.is_none() {
            self.first_frame = Some((shown - self.began_ms) as f32);
        }
        // a step that no frame has drawn before: how long the finger's move took to be seen
        if moved > self.shown_step {
            self.age.add((shown - moved) as f32);
            self.shown_step = moved;
            if self.first_step_shown.is_none()
                && let Some(first) = self.first_step
                && moved >= first
            {
                self.first_step_shown = Some((shown - first) as f32);
            }
        }
        if let Some(last) = self.last_frame {
            let gap = now.duration_since(last);
            if gap >= STOPPED {
                self.stops += 1;
                if self.stopped.len() < MOST_NAMED {
                    self.stopped.push((ms(last.duration_since(self.began)), ms(gap)));
                }
            }
        }
        self.last_frame = Some(now);
    }

    fn waited(&mut self, place: String, holder: String, waited: Duration) {
        self.wait_count += 1;
        self.wait_total += ms(waited);
        let at = (self.since() - ms(waited)).max(0.0);
        let wait = Wait { at, ms: ms(waited), place, holder };
        if self.waits.len() < MOST_NAMED {
            self.waits.push(wait);
        } else if let Some(least) = self.waits.iter_mut().min_by(|a, b| a.ms.total_cmp(&b.ms))
            && least.ms < wait.ms
        {
            *least = wait;
        }
    }

    fn line(&mut self, lasted: Duration, autosave: &str) -> String {
        let w = self.worst;
        let stopped = if self.stops == 0 {
            "none".to_owned()
        } else {
            let named: Vec<String> = self.stopped.iter().map(|(at, gap)| format!("{gap:.0} ms at +{at:.0} ms")).collect();
            let more = if self.stops as usize > named.len() { ", ..." } else { "" };
            format!("{} ({}{})", self.stops, named.join(", "), more)
        };
        let waits = if self.wait_count == 0 {
            "none".to_owned()
        } else {
            let mut worst: Vec<&Wait> = self.waits.iter().collect();
            worst.sort_by(|a, b| b.ms.total_cmp(&a.ms));
            let named: Vec<String> = worst
                .iter()
                .take(3)
                .map(|w| format!("{:.0} ms at +{:.0} ms at {}: {}", w.ms, w.at, w.place, w.holder))
                .collect();
            format!("{} ({:.0} ms all told; the longest: {})", self.wait_count, self.wait_total, named.join("; "))
        };
        let memory = |m: Option<u64>| m.map_or("unknown".to_owned(), |b| format!("{} MiB", b >> 20));
        let memory = format!("{} at the start, {} at the end", memory(self.memory_start), memory(self.memory_end));
        let first = self.first_frame.map_or("none".to_owned(), |f| format!("{f:.1} ms"));
        let first_shown = self.first_step_shown.map_or("not drawn".to_owned(), |f| format!("{f:.1} ms"));
        let since = self.since_stroke.map_or("no stroke before it".to_owned(), |s| format!("the last stroke ended {s} ms before it began"));
        format!(
            "gesture #{} on {}x{} lasted {:.0} ms | {} batches: arrive {} took {} | {} view steps: the first shown {} after its touch, age {} | {} frames: interval {} draw {} acquire {} present {} | first frame {} | stopped {} | render CPU at most: prep {:.1}, stamps {:.1}, commit {:.1}, other {:.1}, composite {:.1}, display {:.1}, submit {:.1}, outside it {:.1} | memory free for apps: {} | waits for the canvas {} | {}; autosave: at the start {}, at the end {}",
            self.number,
            self.canvas.0,
            self.canvas.1,
            ms(lasted),
            self.batches,
            self.arrive.summary(),
            self.took.summary(),
            self.steps,
            first_shown,
            self.age.summary(),
            self.frames,
            self.interval.summary(),
            self.draw.summary(),
            self.acquire.summary(),
            self.present.summary(),
            first,
            stopped,
            w.prep,
            w.stamps,
            w.commit,
            w.other,
            w.composite,
            w.display,
            w.submit,
            w.outside,
            memory,
            waits,
            since,
            self.autosave_at_start,
            autosave,
        )
    }
}

fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

struct Probe {
    open: Option<Gesture>,
    count: u64,
    last_stroke: Option<Instant>,
    /// The stamp of the newest step the view has taken (0: none), for the frame that draws it.
    newest_step: f64,
    autosave: Autosave,
    lines: Vec<String>,
    /// The last line a wait on the canvas made of itself, and the ones kept back since.
    last_wait_line: Option<Instant>,
    kept_back: u32,
}

static PROBE: Mutex<Probe> = Mutex::new(Probe {
    open: None,
    count: 0,
    last_stroke: None,
    newest_step: 0.0,
    autosave: Autosave { running: None, ended: None, held_ms: 0.0, total_ms: 0.0 },
    lines: Vec::new(),
    last_wait_line: None,
    kept_back: 0,
});

fn probe() -> MutexGuard<'static, Probe> {
    PROBE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the autosave is doing now, as the line says it.
fn autosave_said(a: &Autosave) -> String {
    match (a.running, a.ended) {
        (Some(since), _) => format!("running (for {} ms)", since.elapsed().as_millis()),
        (None, Some(ended)) => format!(
            "idle (its last save ended {} ms before; it took {:.0} ms, holding the canvas {:.0} ms at most at once)",
            ended.elapsed().as_millis(),
            a.total_ms,
            a.held_ms
        ),
        (None, None) => "not yet run".to_owned(),
    }
}

impl Probe {
    /// Closes the open gesture (lasted `lasted`): its line is made now, and logged by the next frame.
    fn close(&mut self, lasted: Duration) {
        let said = autosave_said(&self.autosave);
        if let Some(mut g) = self.open.take()
            && self.lines.len() < MOST_LINES
            && (g.frames > 0 || g.batches > 0)
        {
            g.memory_end = crate::device::memory_available();
            let line = g.line(lasted, &said);
            self.lines.push(line);
        }
    }
}

/// Two fingers came down on the canvas: a gesture begins (`touch_ms` its time on the uptime clock).
pub(crate) fn began(touch_ms: f64, canvas: (u32, u32)) {
    if !on() {
        return;
    }
    let mut p = probe();
    let lasted = p.open.as_ref().map_or(Duration::ZERO, |g| g.began.elapsed());
    p.close(lasted);
    p.count += 1;
    p.newest_step = 0.0;
    let since = p.last_stroke.map(|at| at.elapsed().as_millis());
    let said = autosave_said(&p.autosave);
    let n = p.count;
    let mut g = Gesture::new(n, touch_ms, canvas, since, said);
    g.memory_start = crate::device::memory_available();
    // the frames' intervals count from the gesture's first frame
    g.last_frame = None;
    p.open = Some(g);
}

/// The fingers of the gesture lifted: its line is made, and logged with the next frame.
pub(crate) fn ended() {
    if !on() {
        return;
    }
    let mut p = probe();
    let lasted = p.open.as_ref().map_or(Duration::ZERO, |g| g.began.elapsed());
    p.close(lasted);
}

/// A stroke ended (the work that follows it is what the next gesture's line counts from).
pub(crate) fn stroke_ended() {
    if on() {
        probe().last_stroke = Some(Instant::now());
    }
}

/// The core was handed the touches of one input batch, whose newest event is stamped `newest_ms` on
/// the uptime clock (0: none), at `handed_ms`; it took `took`.
pub(crate) fn batch(newest_ms: f64, handed_ms: f64, took: Duration) {
    if !on() {
        return;
    }
    let mut p = probe();
    if let Some(g) = p.open.as_mut() {
        let arrive = if newest_ms > 0.0 { (handed_ms - newest_ms).max(0.0) as f32 } else { 0.0 };
        g.batch(arrive, took);
    }
}

/// The view took a step of the fingers whose newest input is stamped `event_ms` (the canvas has it).
pub(crate) fn view_stepped(event_ms: f64) {
    if !on() {
        return;
    }
    let mut p = probe();
    if event_ms > p.newest_step {
        p.newest_step = event_ms;
    }
    if let Some(g) = p.open.as_mut() {
        g.stepped(event_ms);
    }
}

/// The stamp of the newest step the view has taken, read by a frame as it begins (0: none).
pub(crate) fn newest_step() -> f64 {
    if on() { probe().newest_step } else { 0.0 }
}

/// A frame was drawn and presented (it began after the view's steps up to `moved`); the lines made
/// so far go to the log from here, off the app's own thread.
pub(crate) fn frame(f: Frame, moved: f64) {
    if !on() {
        return;
    }
    let now = Instant::now();
    let shown = uptime_ms();
    let lines = {
        let mut p = probe();
        let abandoned = p.open.as_ref().is_some_and(|g| now.duration_since(g.last_touch) > ABANDONED);
        if abandoned {
            let lasted = p.open.as_ref().map_or(Duration::ZERO, |g| g.last_touch.duration_since(g.began));
            p.close(lasted);
        }
        if let Some(g) = p.open.as_mut() {
            g.frame(&f, moved, shown, now);
        }
        std::mem::take(&mut p.lines)
    };
    for line in lines {
        log::info!("{line}");
    }
}

/// Something waited `waited` on the canvas at `place`, which `holder` held as the wait began: the
/// open gesture counts it, and it has a line of its own, logged with the next frame's (at most four
/// a second; the ones kept back are counted in the next).
pub(crate) fn waited(place: String, holder: String, waited: Duration) {
    if !on() {
        return;
    }
    let mut p = probe();
    if let Some(g) = p.open.as_mut() {
        g.waited(place.clone(), holder.clone(), waited);
    }
    let now = Instant::now();
    if p.last_wait_line.is_some_and(|at| now.duration_since(at) < Duration::from_millis(250)) {
        p.kept_back += 1;
        return;
    }
    p.last_wait_line = Some(now);
    let more = std::mem::take(&mut p.kept_back);
    let more = if more > 0 { format!(" (and {more} more waits just before it)") } else { String::new() };
    // the line goes out with the next frame's: this runs with the canvas in hand
    if p.lines.len() < MOST_LINES {
        p.lines.push(format!("waited {:.0} ms for the canvas at {place}: {holder}{more}", ms(waited)));
    }
}

/// Something waited `waited` on the canvas and has said so already (at a second's wait): only the
/// open gesture counts it.
pub(crate) fn waited_said(place: String, holder: String, waited: Duration) {
    if !on() {
        return;
    }
    if let Some(g) = probe().open.as_mut() {
        g.waited(place, holder, waited);
    }
}

/// When a finger or the pen last touched the canvas (put down, moved or lifted), on the uptime
/// clock as `f64::to_bits` (0: never). Kept whether or not the log is on: the autosave goes by it.
static LAST_TOUCH: AtomicU64 = AtomicU64::new(0);

/// A finger or the pen touched the canvas.
pub(crate) fn touched() {
    LAST_TOUCH.store(uptime_ms().to_bits(), Ordering::Relaxed);
}

/// Whether the canvas was touched within the last `within` (never touched: no).
pub(crate) fn touched_within(within: Duration) -> bool {
    let at = f64::from_bits(LAST_TOUCH.load(Ordering::Relaxed));
    at > 0.0 && uptime_ms() - at < within.as_secs_f64() * 1000.0
}

/// The autosave began a save.
pub(crate) fn autosave_began() {
    if on() {
        probe().autosave.running = Some(Instant::now());
    }
}

/// The autosave's save ended: it took `total`, and held the canvas `held` at most at once.
pub(crate) fn autosave_ended(total: Duration, held: Duration) {
    if on() {
        probe().autosave = Autosave { running: None, ended: Some(Instant::now()), held_ms: ms(held), total_ms: ms(total) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(draw: f32, interval: Option<f32>) -> Frame {
        Frame {
            newest: 0.0,
            started: 0.0,
            acquire: Duration::from_micros(300),
            draw: Duration::from_secs_f32(draw / 1000.0),
            present: Duration::from_micros(900),
            interval,
            render: procraft_gpu::RenderTimes::default(),
        }
    }

    #[test]
    fn a_gesture_says_its_frames_its_stops_and_its_waits() {
        let mut g = Gesture::new(7, 1000.0, (10000, 10000), Some(1850), "idle".to_owned());
        let t0 = Instant::now();
        for i in 0..5 {
            g.batch(3.0 + i as f32, Duration::from_millis(2));
        }
        g.stepped(1030.0);
        g.stepped(1046.0);
        // the first frame has the first step, the second the next, the third nothing new
        g.frame(&frame(2.0, None), 1030.0, 1050.0, t0);
        g.frame(&frame(3.0, Some(16.0)), 1046.0, 1066.0, t0 + Duration::from_millis(16));
        // frames not drawn for 400 ms
        g.frame(&frame(2.5, Some(400.0)), 1046.0, 1500.0, t0 + Duration::from_millis(416));
        g.waited("touch.rs:1026".to_owned(), "taken at project.rs:527 on autosave 700 ms before".to_owned(), Duration::from_millis(640));
        let line = g.line(Duration::from_millis(2310), "running (for 640 ms)");
        assert!(line.starts_with("gesture #7 on 10000x10000 lasted 2310 ms | 5 batches"), "{line}");
        assert!(line.contains("2 view steps: the first shown 20.0 ms after its touch, age 20.0/20.0/20.0"), "{line}");
        assert!(line.contains("3 frames"), "{line}");
        assert!(line.contains("first frame 50.0 ms"), "{line}");
        assert!(line.contains("stopped 1 (400 ms at +16 ms)"), "{line}");
        assert!(line.contains("waits for the canvas 1 (640 ms all told; the longest: 640 ms at +"), "{line}");
        assert!(line.contains("at touch.rs:1026: taken at project.rs:527 on autosave 700 ms before"), "{line}");
        assert!(line.contains("the last stroke ended 1850 ms before it began"), "{line}");
        assert!(line.ends_with("autosave: at the start idle, at the end running (for 640 ms)"), "{line}");
    }

    #[test]
    fn a_gesture_says_the_memory_free_for_apps_at_its_ends() {
        let mut g = Gesture::new(1, 0.0, (10000, 10000), None, "idle".to_owned());
        g.memory_start = Some(2300 << 20);
        g.memory_end = Some(900 << 20);
        let line = g.line(Duration::from_millis(10), "idle");
        assert!(line.contains("memory free for apps: 2300 MiB at the start, 900 MiB at the end"), "{line}");
        let mut g = Gesture::new(2, 0.0, (10000, 10000), None, "idle".to_owned());
        let line = g.line(Duration::from_millis(10), "idle");
        assert!(line.contains("memory free for apps: unknown at the start, unknown at the end"), "{line}");
    }

    #[test]
    fn a_gesture_with_nothing_wrong_says_none() {
        let mut g = Gesture::new(1, 0.0, (2048, 2048), None, "not yet run".to_owned());
        let t0 = Instant::now();
        g.batch(2.0, Duration::from_millis(1));
        g.frame(&frame(1.0, None), 0.0, 12.0, t0);
        g.frame(&frame(1.0, Some(8.3)), 0.0, 20.0, t0 + Duration::from_millis(8));
        let line = g.line(Duration::from_millis(500), "idle");
        assert!(line.contains("stopped none"), "{line}");
        assert!(line.contains("waits for the canvas none"), "{line}");
        assert!(line.contains("no stroke before it"), "{line}");
        // no step was drawn: it says so rather than a time
        assert!(line.contains("0 view steps: the first shown not drawn after its touch, age -"), "{line}");
    }

    #[test]
    fn only_the_longest_waits_are_kept() {
        let mut g = Gesture::new(1, 0.0, (64, 64), None, String::new());
        for ms in [40u64, 50, 60, 70, 80, 90, 100, 30, 35] {
            g.waited("a".to_owned(), "b".to_owned(), Duration::from_millis(ms));
        }
        assert_eq!(g.wait_count, 9);
        assert_eq!(g.waits.len(), MOST_NAMED);
        let least = g.waits.iter().map(|w| w.ms).fold(f32::MAX, f32::min);
        assert!(least >= 49.9, "{least}");
    }

    #[test]
    fn a_step_a_frame_began_before_is_not_counted_as_drawn_by_it() {
        let mut g = Gesture::new(1, 0.0, (64, 64), None, String::new());
        let t0 = Instant::now();
        // the first frame began before any step: no step is shown by it
        g.frame(&frame(1.0, None), 0.0, 10.0, t0);
        assert!(g.first_step_shown.is_none());
        g.stepped(100.0);
        // a frame that began before the step still says 0
        g.frame(&frame(1.0, Some(8.0)), 0.0, 120.0, t0 + Duration::from_millis(8));
        assert!(g.first_step_shown.is_none());
        // the next began after it: shown 35 ms after the finger's move
        g.frame(&frame(1.0, Some(8.0)), 100.0, 135.0, t0 + Duration::from_millis(16));
        assert_eq!(g.first_step_shown, Some(35.0));
    }
}
