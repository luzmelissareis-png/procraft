//! The render thread: owns the window's surface and draws a frame whenever something changed.

use std::sync::Arc;
use std::time::{Duration, Instant};

use procraft_engine::profile::Profile;
use procraft_gpu::{Gpu, wgpu};

use crate::Shared;
use crate::frame::{configure, screen_profile};

/// The window drawn into: Android's native window, or the iPad app's `CAMetalLayer`.
#[cfg(target_os = "android")]
type Window = ndk::native_window::NativeWindow;
#[cfg(target_os = "ios")]
type Window = crate::layer::Layer;

pub(crate) fn run(shared: Arc<Shared>, window: Window) {
    let own = shared.lock().gpu.as_ref().map(|g| g.instance.clone());
    // the app's device (waited for while it is being made), else one made for this window and
    // kept for every artwork after
    let mut kept = crate::device::kept();
    // one lost holds and draws nothing: this artwork makes a new one, and opens as last saved
    if kept.as_ref().is_some_and(Gpu::is_lost) {
        log::warn!("the GPU device was lost: making a new one");
        *kept = None;
    }
    // where to make a device from, if there is none to draw with
    let from = if own.is_none() && kept.is_none() { crate::device::first_backend() } else { 0 };
    // until the canvas first shows, a crash counts against the device's backend
    let mut showing = crate::device::Showing::begin();
    let mut instance = own
        .clone()
        .or_else(|| kept.as_ref().map(|g| g.instance.clone()))
        .or_else(|| Gpu::instance_after(from))
        .unwrap_or_else(Gpu::instance);
    // while a device is still to be made, a backend that can't make the window's surface gives way
    // to the next (one whose driver can draw offscreen but not on a window would otherwise leave
    // the canvas blank)
    let count = Gpu::backend_count().max(1);
    let choosing = own.is_none() && kept.is_none();
    let mut tries = 0;
    let mut surface = loop {
        match crate::window::create_surface(&instance, &window) {
            Ok(s) => break s,
            Err(e) => {
                let next =
                    (choosing && tries + 1 < count).then(|| Gpu::instance_after((from + tries + 1) % count)).flatten();
                let Some(next) = next else { return fail(&shared, e) };
                log::warn!("the window's surface: {e}; trying the next backend");
                tries += 1;
                instance = next;
            }
        }
    };
    let device = if own.is_some() {
        None
    } else if let Some(gpu) = kept.as_ref() {
        Some(gpu.clone())
    } else {
        // the first instance, from the backend the app starts on, that makes a device for the
        // window (see `Gpu::instance_after`, `device::first_backend`)
        loop {
            let backend = (from + tries) % count;
            crate::device::trying(backend);
            match Gpu::for_surface(instance.clone(), &surface) {
                Ok(gpu) => {
                    crate::device::made_on(backend);
                    showing = crate::device::Showing::begin();
                    *kept = Some(gpu.clone());
                    break Some(gpu);
                }
                Err(e) => {
                    // the next backend that makes the window's surface, if any is left
                    let mut why = e.to_string();
                    let made = loop {
                        tries += 1;
                        let next = if tries < count { Gpu::instance_after((from + tries) % count) } else { None };
                        let Some(next) = next else { break None };
                        log::warn!("{why}; trying the next backend");
                        match crate::window::create_surface(&next, &window) {
                            Ok(s) => break Some((next, s)),
                            Err(e) => why = format!("the window's surface: {e}"),
                        }
                    };
                    let Some((next, s)) = made else { return fail(&shared, why) };
                    surface = s;
                    instance = next;
                }
            }
        }
    };
    drop(kept);
    if let Some(gpu) = device {
        // it holds the session's layers from now on
        shared.lock().gpu.get_or_insert(gpu);
    }
    shared.make_canvas();
    let queue = {
        let mut st = shared.lock();
        st.reconfigure = true;
        st.needs_frame = true;
        st.gpu.as_ref().map(|g| g.queue.clone())
    };
    let Some(queue) = queue else { return };

    let mut config: Option<wgpu::SurfaceConfiguration> = None;
    // whether the surface was last configured asking for wide colour
    let mut wide = false;
    let mut last_present: Option<Instant> = None;
    // when the last frame was begun
    let mut last_frame: Option<Instant> = None;
    let started = Instant::now();
    let mut pipelines_kept = false;
    loop {
        let (size, reconfigure, wants_wide) = {
            let mut st = shared.lock();
            loop {
                // a device lost draws nothing again: there is only its stopping to wait for
                while !st.stop && (!st.needs_frame || st.gpu.as_ref().is_some_and(Gpu::is_lost)) {
                    // a frame due later (the selection's bands drifting) comes then, unless asked
                    // sooner
                    match st.frame_due.filter(|_| !st.gpu.as_ref().is_some_and(Gpu::is_lost)) {
                        Some(at) => {
                            if shared.wake.wait_until(&mut st, at).timed_out() {
                                st.frame_due = None;
                                st.needs_frame = true;
                            }
                        }
                        None => shared.wake.wait(&mut st),
                    }
                }
                // no sooner after the last than the screen shows a new one: a frame drawn sooner
                // would never be seen (while input comes faster than the screen refreshes), and on
                // a slow GPU it would hold up the one that is. What comes meanwhile goes in it.
                // (Work done a part a render, remaking the caches, goes on as fast as it can.)
                let working = st.canvas.as_ref().is_some_and(procraft_gpu::Canvas::wants_render);
                let spacing = st.frame_spacing.filter(|_| !working);
                let next = last_frame.zip(spacing).map(|(at, spacing)| at + spacing);
                match next {
                    Some(at) if !st.stop && Instant::now() < at => _ = shared.wake.wait_until(&mut st, at),
                    _ => break,
                }
            }
            last_frame = Some(Instant::now());
            shared.took_back();
            if st.stop {
                break;
            }
            (st.window_size, std::mem::replace(&mut st.reconfigure, false), st.wide_colour())
        };
        // configured again too when the canvas comes to want wide colour or stops (its profile
        // changed, or the app's setting)
        if reconfigure || config.is_none() || wants_wide != wide {
            let st = shared.lock();
            let Some(gpu) = st.gpu.as_ref() else { break };
            config = configure(gpu, &surface, size, wants_wide);
            wide = wants_wide;
        }
        let Some(format) = config.as_ref().map(|c| c.format) else {
            std::thread::sleep(Duration::from_millis(16));
            continue;
        };
        let screen = config.as_ref().map_or(Profile::Srgb, screen_profile);
        // wait for the next image before looking at the input, so the frame shows the latest
        let acquiring = Instant::now();
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                shared.lock().reconfigure = true;
                f
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                shared.lock().reconfigure = true;
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
        };
        let acquired = acquiring.elapsed();
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (drawn, newest, moved, started_ms, interval, render) = {
            let mut guard = shared.lock();
            let st = &mut *guard;
            let held = Instant::now();
            // (for the latency probe: latency.rs)
            let started_ms = crate::latency::uptime_ms();
            let newest = crate::latency::newest_event();
            // (and for the gesture probe: the newest step of two fingers the view has taken, which
            // this frame draws)
            let moved = crate::gesture_log::newest_step();
            // the window changed size while the image was awaited (the device turned): the view is
            // already for the new size, so this image is let go and the surface configured again
            if st.window_size != size {
                continue;
            }
            st.draw_frame(&view, format, size, screen, started);
            // where the canvas's render spent the CPU's time in the frame (for the latency log)
            let render = st.canvas.as_mut().map(procraft_gpu::Canvas::take_render_times).unwrap_or_default();
            let now = Instant::now();
            let mut interval = None;
            if let Some(prev) = last_present {
                st.frame_interval_ms = now.duration_since(prev).as_secs_f32() * 1000.0;
                interval = Some(st.frame_interval_ms);
            }
            last_present = Some(now);
            let drawn = held.elapsed();
            // everything else waits on the lock meanwhile
            if held.elapsed() > SLOW_FRAME {
                log::warn!(
                    "a frame held the canvas {} ms ({})",
                    held.elapsed().as_millis(),
                    crate::latency::divided(&render, held.elapsed().as_secs_f32() * 1000.0)
                );
            }
            // whoever waited on the lock meanwhile (a touch) has it next, before this thread's
            // next frame
            parking_lot::MutexGuard::unlock_fair(guard);
            (drawn, newest, moved, started_ms, interval, render)
        };
        let presenting = Instant::now();
        queue.present(frame);
        let told = crate::latency::Frame {
            newest,
            started: started_ms,
            acquire: acquired,
            draw: drawn,
            present: presenting.elapsed(),
            interval,
            render,
        };
        crate::latency::frame(told);
        crate::gesture_log::frame(told, moved);
        showing.shown();
        if !std::mem::replace(&mut pipelines_kept, true) {
            keep_pipelines(&shared);
        }
    }
    drop(surface);
    drop(window);
}

/// Keeps the device's pipelines for the next run (see [`Gpu::keep_pipelines`]): the screen's,
/// which a canvas's first frame makes, with the canvases'. On a thread of its own (it writes a
/// file).
fn keep_pipelines(shared: &Shared) {
    let Some(gpu) = shared.lock().gpu.clone() else { return };
    let thread = std::thread::Builder::new().name("procraft-keep-pipelines".to_owned());
    if let Err(e) = thread.spawn(move || gpu.keep_pipelines()) {
        log::warn!("keeping the pipelines: {e}");
    }
}

/// A frame that holds the canvas longer than this is logged: touches wait on it.
const SLOW_FRAME: Duration = Duration::from_millis(200);

/// How often the second display looks for a new frame of the main window.
const PROJECTION_POLL: Duration = Duration::from_millis(8);

/// Project canvas's thread: the whole canvas fitted and centred on black on a second display,
/// drawn again after each frame of the main window.
pub(crate) fn project(shared: Arc<Shared>, window: Window) {
    // the device comes with the main window
    let instance = loop {
        {
            let st = shared.lock();
            if st.projection_stop {
                return;
            }
            if let Some(gpu) = st.gpu.as_ref() {
                break gpu.instance.clone();
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let surface = match crate::window::create_surface(&instance, &window) {
        Ok(s) => s,
        Err(e) => return fail(&shared, e),
    };
    let Some(queue) = shared.lock().gpu.as_ref().map(|g| g.queue.clone()) else { return };
    let mut config: Option<wgpu::SurfaceConfiguration> = None;
    let mut size = (0, 0);
    let mut wide = false;
    let mut drawn: Option<u64> = None;
    loop {
        let (wanted, frames, wants_wide) = {
            let st = shared.lock();
            if st.projection_stop {
                break;
            }
            (st.projection_size, st.frames, st.wide_colour())
        };
        if wanted != size || config.is_none() || wants_wide != wide {
            size = wanted;
            let st = shared.lock();
            let Some(gpu) = st.gpu.as_ref() else { break };
            config = configure(gpu, &surface, size, wants_wide);
            wide = wants_wide;
            drawn = None;
        }
        let Some(format) = config.as_ref().map(|c| c.format) else {
            std::thread::sleep(Duration::from_millis(16));
            continue;
        };
        if drawn == Some(frames) {
            std::thread::sleep(PROJECTION_POLL);
            continue;
        }
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                config = None;
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut st = shared.lock();
            if st.projection_size != size {
                continue;
            }
            let screen = config.as_ref().map_or(Profile::Srgb, screen_profile);
            st.draw_fitted(&view, format, size, screen);
        }
        drawn = Some(frames);
        queue.present(frame);
    }
    // the picture goes with the canvas: the display is left black
    if config.is_some()
        && let wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) =
            surface.get_current_texture()
    {
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        if let Some(gpu) = shared.lock().gpu.as_ref() {
            let mut encoder =
                gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("projection clear") });
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("projection clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            }));
            gpu.queue.submit([encoder.finish()]);
        }
        queue.present(frame);
    }
    drop(surface);
    drop(window);
}

fn fail(shared: &Shared, reason: String) {
    log::error!("render thread: {reason}");
    shared.lock().error = Some(reason);
}
