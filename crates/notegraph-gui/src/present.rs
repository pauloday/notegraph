//! Presenting CPU-drawn frames on Wayland through shared memory, with as
//! few full-window buffers as the compositor allows.
//!
//! A frame is drawn into a `wl_shm` buffer, which is then attached to the
//! window's surface and committed. Until the compositor releases it, the
//! buffer must not be drawn into again. Many compositors (KWin, Mutter,
//! wlroots with a GPU renderer) copy a committed buffer at once and
//! release it straight away, so the next frame can reuse it: one buffer is
//! enough. Others (wlroots' pixman renderer) keep the shown buffer until
//! the next is committed, so a second is needed while drawing.
//!
//! So buffers are made only when needed, at most [`MAX_BUFFERS`] of them:
//! a frame reuses a released buffer, and only if none is released is
//! another made (or, at the most, the frame waits for one). A spare that
//! no frame has needed for [`SPARE_KEPT`] is freed, so an idle window keeps
//! a single buffer. softbuffer, used before, always kept two.
//!
//! The surface and connection are winit's own (its `wl_display`, through
//! the system libwayland), so winit keeps handling the window and input.

use std::error::Error;
use std::fs::File;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use memmap2::MmapMut;
use rustix::fs::{MemfdFlags, SealFlags};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use winit::raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use winit::window::Window;

/// Most buffers kept at once: one shown, one drawn into.
pub const MAX_BUFFERS: usize = 2;

/// How long a spare buffer is kept after the last frame that needed it:
/// long enough not to remake it between the frames of a pan or a drag.
pub const SPARE_KEPT: Duration = Duration::from_secs(1);

/// A window's surface, presenting frames from shared memory.
pub struct ShmSurface {
    buffers: Vec<Buffer>,
    /// The buffer presented last, which a compositor may still be
    /// showing from.
    shown: Option<usize>,
    /// When a frame last needed a buffer besides the shown one, because
    /// the compositor had not released it.
    spare_needed: Instant,
    surface: wl_surface::WlSurface,
    shm: wl_shm::WlShm,
    queue: EventQueue<State>,
    qh: QueueHandle<State>,
    /// Declared last, so dropped after the objects made on it.
    _connection: Connection,
}

/// A frame being drawn: the buffer's `0RGB` pixels, row by row.
pub struct ShmFrame<'a> {
    surface: &'a mut ShmSurface,
    index: usize,
}

impl ShmSurface {
    /// Presents to `window`'s surface, on winit's Wayland connection.
    ///
    /// The window must outlive this surface: the connection and surface
    /// are borrowed from it.
    pub fn new(window: &Window) -> Result<Self, Box<dyn Error>> {
        let RawDisplayHandle::Wayland(display) = window.display_handle()?.as_raw() else {
            return Err("not a Wayland window".into());
        };
        let RawWindowHandle::Wayland(handle) = window.window_handle()?.as_raw() else {
            return Err("not a Wayland window".into());
        };
        // SAFETY: the display is winit's, alive as long as the window,
        // which outlives this surface (see above).
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<State>(&connection)?;
        let qh = queue.handle();
        let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
        // SAFETY: the pointer is the window's live `wl_surface`.
        let id = unsafe {
            ObjectId::from_ptr(
                wl_surface::WlSurface::interface(),
                handle.surface.as_ptr().cast(),
            )
        }?;
        let surface = wl_surface::WlSurface::from_id(&connection, id)?;
        Ok(Self {
            buffers: Vec::new(),
            shown: None,
            spare_needed: Instant::now(),
            surface,
            shm,
            queue,
            qh,
            _connection: connection,
        })
    }

    /// A buffer of `width`×`height` pixels to draw the next frame into,
    /// waiting for the compositor to release one if all are in use. Its
    /// pixels are left from an earlier frame: draw every one.
    pub fn frame(&mut self, width: u32, height: u32) -> Result<ShmFrame<'_>, Box<dyn Error>> {
        let size = (width.max(1) as i32, height.max(1) as i32);
        // Releases read off the socket since the last frame.
        self.queue.dispatch_pending(&mut State)?;
        let index = loop {
            let states: Vec<_> = self.buffers.iter().map(Buffer::state).collect();
            match choose(&states, size) {
                Choice::Reuse(i) => break i,
                Choice::Remake(i) => {
                    self.buffers[i] = Buffer::new(&self.shm, &self.qh, size)?;
                    break i;
                }
                Choice::Make => {
                    self.buffers.push(Buffer::new(&self.shm, &self.qh, size)?);
                    break self.buffers.len() - 1;
                }
                Choice::Wait => {
                    self.queue.blocking_dispatch(&mut State)?;
                }
            }
        };
        if self.shown.is_some_and(|shown| shown != index) {
            self.spare_needed = Instant::now();
        }
        Ok(ShmFrame {
            surface: self,
            index,
        })
    }

    /// Frees spare buffers no frame has needed for [`SPARE_KEPT`], as of
    /// `now`. One the compositor still holds is tried again later.
    pub fn trim(&mut self, now: Instant) {
        if self.next_trim().is_none_or(|at| at > now) {
            return;
        }
        let _ = self.queue.dispatch_pending(&mut State);
        let states: Vec<_> = self.buffers.iter().map(Buffer::state).collect();
        let kept = kept_buffers(&states, self.shown);
        let mut index = 0;
        self.buffers.retain(|_| {
            index += 1;
            kept.contains(&(index - 1))
        });
        self.shown = self
            .shown
            .and_then(|shown| kept.iter().position(|&k| k == shown));
        if self.buffers.len() > 1 {
            self.spare_needed = now;
        }
    }

    /// When [`ShmSurface::trim`] next has something to do, if ever.
    pub fn next_trim(&self) -> Option<Instant> {
        (self.buffers.len() > 1).then_some(self.spare_needed + SPARE_KEPT)
    }
}

impl ShmFrame<'_> {
    /// Shows the frame: the buffer is attached to the surface, all of it
    /// damaged, and committed.
    pub fn present(self) -> Result<(), Box<dyn Error>> {
        let ShmFrame { surface, index } = self;
        let buffer = &surface.buffers[index];
        buffer.released.store(false, Ordering::SeqCst);
        surface.surface.attach(Some(&buffer.buffer), 0, 0);
        let (width, height) = buffer.size;
        if surface.surface.version() >= 4 {
            surface.surface.damage_buffer(0, 0, width, height);
        } else {
            surface.surface.damage(0, 0, i32::MAX, i32::MAX);
        }
        surface.surface.commit();
        surface.shown = Some(index);
        surface.queue.flush()?;
        Ok(())
    }
}

impl std::ops::Deref for ShmFrame<'_> {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        self.surface.buffers[self.index].pixels()
    }
}

impl std::ops::DerefMut for ShmFrame<'_> {
    fn deref_mut(&mut self) -> &mut [u32] {
        self.surface.buffers[self.index].pixels_mut()
    }
}

/// What the next frame is drawn into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    /// This released buffer, already the right size.
    Reuse(usize),
    /// This released buffer, made again at the new size.
    Remake(usize),
    /// A new buffer, as every one is in use and there may be more.
    Make,
    /// Wait for one to be released.
    Wait,
}

/// A buffer as far as choosing goes: whether the compositor has released
/// it, and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BufferState {
    released: bool,
    size: (i32, i32),
}

/// What to draw a frame of `size` into, given the buffers kept.
fn choose(buffers: &[BufferState], size: (i32, i32)) -> Choice {
    let released = |b: &&BufferState| b.released;
    if let Some(i) = buffers.iter().position(|b| b.released && b.size == size) {
        Choice::Reuse(i)
    } else if let Some(i) = buffers.iter().position(|b| released(&b)) {
        Choice::Remake(i)
    } else if buffers.len() < MAX_BUFFERS {
        Choice::Make
    } else {
        Choice::Wait
    }
}

/// The buffers to keep once spares are no longer needed: the one `shown`
/// last, and any the compositor still holds.
fn kept_buffers(buffers: &[BufferState], shown: Option<usize>) -> Vec<usize> {
    let kept: Vec<usize> = (0..buffers.len())
        .filter(|&i| Some(i) == shown || !buffers[i].released)
        .collect();
    if kept.is_empty() {
        // Nothing shown yet: one is enough.
        (0..buffers.len().min(1)).collect()
    } else {
        kept
    }
}

/// One shared-memory buffer the size of the window.
struct Buffer {
    buffer: wl_buffer::WlBuffer,
    map: MmapMut,
    size: (i32, i32),
    /// Set when the compositor releases the buffer, cleared on attach.
    released: Arc<AtomicBool>,
}

impl Buffer {
    fn new(
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<State>,
        (width, height): (i32, i32),
    ) -> Result<Self, Box<dyn Error>> {
        let bytes = i32::try_from(width as i64 * height as i64 * 4)?;
        let file = File::from(rustix::fs::memfd_create(
            c"notegraph-frame",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )?);
        file.set_len(bytes as u64)?;
        // The compositor maps it too: it must not shrink under it.
        rustix::fs::fcntl_add_seals(&file, SealFlags::SHRINK | SealFlags::SEAL)?;
        // SAFETY: the file is ours alone (the compositor only reads it),
        // sealed against shrinking.
        let map = unsafe { MmapMut::map_mut(&file)? };
        let pool = shm.create_pool(file.as_fd(), bytes, qh, ());
        let released = Arc::new(AtomicBool::new(true));
        let buffer = pool.create_buffer(
            0,
            width,
            height,
            width * 4,
            wl_shm::Format::Xrgb8888,
            qh,
            released.clone(),
        );
        // The buffer keeps the pool's memory for as long as it lives.
        pool.destroy();
        Ok(Self {
            buffer,
            map,
            size: (width, height),
            released,
        })
    }

    fn state(&self) -> BufferState {
        BufferState {
            released: self.released.load(Ordering::SeqCst),
            size: self.size,
        }
    }

    fn pixels(&self) -> &[u32] {
        let len = self.size.0 as usize * self.size.1 as usize;
        // SAFETY: the mapping is page-aligned and `len` pixels long.
        unsafe { std::slice::from_raw_parts(self.map.as_ptr().cast(), len) }
    }

    fn pixels_mut(&mut self) -> &mut [u32] {
        let len = self.size.0 as usize * self.size.1 as usize;
        // SAFETY: as above, borrowed mutably through `self`.
        unsafe { std::slice::from_raw_parts_mut(self.map.as_mut_ptr().cast(), len) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

/// Dispatch state for this module's event queue: only releases matter.
struct State;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm::WlShm, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_shm_pool::WlShmPool,
        _: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        released: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            released.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(released: bool, size: (i32, i32)) -> BufferState {
        BufferState { released, size }
    }

    #[test]
    fn a_frame_reuses_a_released_buffer_and_makes_one_only_when_none_is() {
        let size = (800, 600);
        assert_eq!(choose(&[], size), Choice::Make, "the first frame");
        // A compositor that copies and releases at once: one buffer.
        assert_eq!(choose(&[buffer(true, size)], size), Choice::Reuse(0));
        // One that keeps the shown buffer: a second, then they alternate.
        assert_eq!(choose(&[buffer(false, size)], size), Choice::Make);
        let both = [buffer(false, size), buffer(true, size)];
        assert_eq!(choose(&both, size), Choice::Reuse(1));
        // Both held: wait rather than make a third.
        let held = [buffer(false, size), buffer(false, size)];
        assert_eq!(choose(&held, size), Choice::Wait);
    }

    #[test]
    fn a_resized_window_remakes_a_released_buffer_in_place() {
        let (old, new) = ((800, 600), (1024, 768));
        assert_eq!(choose(&[buffer(true, old)], new), Choice::Remake(0));
        // One already the new size is preferred.
        let mixed = [buffer(true, old), buffer(true, new)];
        assert_eq!(choose(&mixed, new), Choice::Reuse(1));
    }

    #[test]
    fn trimming_keeps_the_shown_buffer_and_any_still_held() {
        let size = (800, 600);
        let idle = [buffer(true, size), buffer(false, size)];
        assert_eq!(kept_buffers(&idle, Some(1)), vec![1], "the spare goes");
        // Released and shown: the copy is still what is on screen.
        let copied = [buffer(true, size), buffer(true, size)];
        assert_eq!(kept_buffers(&copied, Some(0)), vec![0]);
        // A spare the compositor has not released yet is kept for now.
        let busy = [buffer(false, size), buffer(false, size)];
        assert_eq!(kept_buffers(&busy, Some(1)), vec![0, 1]);
        assert_eq!(kept_buffers(&copied, None), vec![0]);
    }
}
