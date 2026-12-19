//! The map's background, drawn once and reused while panning.
//!
//! The background (stipple or a wallpaper texture) is fixed to the
//! canvas, so panning only moves it. It is drawn into square tiles laid
//! from the canvas origin and kept between frames: a frame copies the
//! tiles in view (one texture each on the GPU, uploaded once), and only
//! tiles newly scrolled into view are drawn. Anything that changes the
//! pattern itself (wallpaper, colors, scale, seed) is the cache's key;
//! a new key drops every tile.
//!
//! Backgrounds are drawn in a few theme colors, so a tile keeps a byte a
//! pixel into its own palette: a quarter of the memory of its pixels.
//!
//! The map's own backdrop ([`Backdrop::for_map`]) keeps more than the
//! tiles in view: up to [`MAP_KEEP_MB`] megabytes of tiles painted before,
//! dropping the least recently shown first, so panning or zooming back
//! over ground already seen paints nothing. A frame paints no more new
//! tiles itself than fit in [`MAP_PAINT_BUDGET`]; the rest are painted
//! on background threads, nearest the middle of the window first, and
//! show the wallpaper's ground color until they arrive, so a fast zoom
//! or pan never stalls on a costly wallpaper.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use web_time::Instant;

use crate::canvas::Canvas;

/// Side of a tile, in physical pixels.
pub const TILE: usize = 256;

/// Megabytes the map's backdrop may keep in tiles out of view: about 500
/// tiles of a few colors, some eleven screens at 1920×1080.
pub const MAP_KEEP_MB: usize = 32;

/// Time the map's backdrop may spend painting new tiles in one frame,
/// once it has a first screenful; tiles left over are painted on
/// background threads.
pub const MAP_PAINT_BUDGET: Duration = Duration::from_millis(6);

/// A square of background, `size` pixels across.
#[derive(Debug)]
pub struct Tile {
    /// Unique for the life of the process: the GPU renderer keeps one
    /// texture per id.
    pub id: u64,
    pub size: usize,
    pixels: Pixels,
    /// The color most of its pixels are: what shows in its place while
    /// a tile beside it is still to be painted.
    ground: u32,
}

/// A tile's pixels, row-major.
#[derive(Debug)]
enum Pixels {
    /// Each pixel an index into `palette` (`0RGB` colors), which is full
    /// size so any byte indexes it without a bounds check.
    Indexed {
        palette: Box<[u32; 256]>,
        indices: Vec<u8>,
    },
    /// `0RGB` pixels, for a tile of more colors than a byte can index.
    Full(Vec<u32>),
}

impl Tile {
    /// A tile of `pixels`, `size`×`size` `0RGB` pixels.
    pub fn new(id: u64, size: usize, pixels: &[u32]) -> Self {
        debug_assert_eq!(pixels.len(), size * size);
        let pixels = index(pixels).unwrap_or_else(|| Pixels::Full(pixels.to_vec()));
        let ground = match &pixels {
            Pixels::Indexed { palette, indices } => {
                let mut counts = [0u32; 256];
                for &i in indices {
                    counts[i as usize] += 1;
                }
                let most = (0..256).max_by_key(|&i| counts[i]).unwrap_or(0);
                palette[most]
            }
            Pixels::Full(pixels) => pixels.first().copied().unwrap_or(0),
        };
        Self {
            id,
            size,
            pixels,
            ground,
        }
    }

    /// Bytes of memory the tile's pixels take.
    pub fn bytes(&self) -> usize {
        match &self.pixels {
            Pixels::Indexed { indices, .. } => indices.len() + 256 * 4,
            Pixels::Full(pixels) => pixels.len() * 4,
        }
    }

    /// Pixel `i`, counted row by row.
    pub fn pixel(&self, i: usize) -> u32 {
        match &self.pixels {
            Pixels::Indexed { palette, indices } => palette[indices[i] as usize],
            Pixels::Full(pixels) => pixels[i],
        }
    }

    /// Copies `out.len()` pixels from pixel `from` (in one row) into `out`.
    pub fn copy_row(&self, from: usize, out: &mut [u32]) {
        let to = from + out.len();
        match &self.pixels {
            Pixels::Indexed { palette, indices } => {
                for (pixel, &i) in out.iter_mut().zip(&indices[from..to]) {
                    *pixel = palette[i as usize];
                }
            }
            Pixels::Full(pixels) => out.copy_from_slice(&pixels[from..to]),
        }
    }

    /// The pixels as RGBA bytes, opaque, for upload as a texture.
    pub fn rgba(&self) -> Vec<u8> {
        (0..self.size * self.size)
            .flat_map(|i| {
                let p = self.pixel(i);
                [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]
            })
            .collect()
    }
}

/// `pixels` as indices into a palette of their colors, if there are no
/// more than 256 of them.
fn index(pixels: &[u32]) -> Option<Pixels> {
    let mut palette: Vec<u32> = Vec::new();
    let mut indices = Vec::with_capacity(pixels.len());
    // Neighbours are mostly alike: the last color found is tried first.
    let mut last = 0;
    for &pixel in pixels {
        if palette.get(last) != Some(&pixel) {
            last = match palette.iter().position(|&c| c == pixel) {
                Some(i) => i,
                None if palette.len() < 256 => {
                    palette.push(pixel);
                    palette.len() - 1
                }
                None => return None,
            };
        }
        indices.push(last as u8);
    }
    let mut table = Box::new([0; 256]);
    table[..palette.len()].copy_from_slice(&palette);
    Some(Pixels::Indexed {
        palette: table,
        indices,
    })
}

/// The tiles drawn so far for one background, `K` its key.
pub struct Backdrop<K> {
    key: Option<K>,
    tiles: HashMap<(i64, i64), Kept>,
    /// Counts draws, to tell which tiles were shown longest ago.
    clock: u64,
    /// Bytes of the tiles kept.
    bytes: usize,
    /// Bytes of tiles out of view that may be kept; 0 keeps only those in
    /// view and a tile's margin.
    keep_bytes: usize,
    /// Time new tiles may take to paint in one draw; `None` paints all.
    paint_budget: Option<Duration>,
    /// How long a tile took to paint last time, all threads together.
    tile_cost: Option<Duration>,
    /// The color shown where a tile is still to be painted.
    ground: u32,
    /// Paints tiles left over from a frame on background threads; made
    /// the first time one is needed, with `waker` called as each is done.
    painter: Option<Painter>,
    waker: Option<Waker>,
    /// Counts keys, so tiles painted for an old one are thrown away.
    generation: u64,
}

/// Called from a background thread when a tile is painted, to ask for a
/// frame that shows it.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// How a background paints a tile: onto the tile's canvas, with the
/// canvas origin at the given point in it.
pub type Paint = Arc<dyn Fn(&mut Canvas, (i32, i32)) + Send + Sync>;

/// A tile kept, and when it was last shown.
#[derive(Debug)]
struct Kept {
    tile: Rc<Tile>,
    shown: u64,
}

/// The id the next tile drawn gets: one counter for every backdrop (the
/// map's and groups'), as the GPU renderer keeps textures by tile id.
static NEXT_TILE_ID: AtomicU64 = AtomicU64::new(1);

impl<K: std::fmt::Debug> std::fmt::Debug for Backdrop<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backdrop")
            .field("key", &self.key)
            .field("tiles", &self.tiles.len())
            .field("bytes", &self.bytes)
            .field("painter", &self.painter)
            .finish_non_exhaustive()
    }
}

impl<K> Default for Backdrop<K> {
    fn default() -> Self {
        Self {
            key: None,
            tiles: HashMap::new(),
            clock: 0,
            bytes: 0,
            keep_bytes: 0,
            paint_budget: None,
            tile_cost: None,
            ground: 0,
            painter: None,
            waker: None,
            generation: 0,
        }
    }
}

impl<K> Backdrop<K> {
    /// The map's own backdrop: keeps up to [`MAP_KEEP_MB`] megabytes of tiles out
    /// of view, and paints at most [`MAP_PAINT_BUDGET`] of new ones a
    /// frame, the rest on background threads, calling `waker` as each is
    /// done.
    pub fn for_map(waker: Option<Waker>) -> Self {
        Self {
            keep_bytes: MAP_KEEP_MB << 20,
            paint_budget: Some(MAP_PAINT_BUDGET),
            waker,
            ..Self::default()
        }
    }
}

impl<K: PartialEq> Backdrop<K> {
    /// The key of the background drawn last, if any.
    pub fn key(&self) -> Option<&K> {
        self.key.as_ref()
    }

    /// Covers `canvas` with the background `key` names, its canvas origin
    /// at screen position `origin`. `paint(tile_canvas, origin)` draws the
    /// background onto a tile's canvas with the canvas origin at `origin`
    /// in it; it is called only for tiles not drawn before.
    #[cfg(test)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        key: K,
        origin: (i32, i32),
        paint: impl Fn(&mut Canvas, (i32, i32)) + Send + Sync + 'static,
    ) -> bool {
        let (width, height) = canvas.size();
        self.draw_within(
            canvas,
            key,
            origin,
            (0, 0, width as i32, height as i32),
            paint,
        )
    }

    /// Draws the background `key` names, its canvas origin at screen
    /// position `origin`, over the tiles that meet `area` (`x`, `y`, width
    /// and height, on screen); the canvas's clip cuts it to shape.
    /// `paint(tile_canvas, origin)` draws the background onto a tile's
    /// canvas with the canvas origin at `origin` in it; it is called only
    /// for tiles not drawn before.
    ///
    /// Returns whether every tile was drawn: `false` when the paint
    /// budget ran out and some show only the ground color, so the caller
    /// should draw again soon.
    pub fn draw_within(
        &mut self,
        canvas: &mut Canvas,
        key: K,
        origin: (i32, i32),
        (ax, ay, aw, ah): (i32, i32, i32, i32),
        paint: impl Fn(&mut Canvas, (i32, i32)) + Send + Sync + 'static,
    ) -> bool {
        if self.key.as_ref() != Some(&key) {
            self.tiles.clear();
            self.bytes = 0;
            self.tile_cost = None;
            self.key = Some(key);
            self.generation += 1;
        }
        self.clock += 1;
        self.take_painted();
        let (width, height) = canvas.size();
        let ((vx0, vx1), (vy0, vy1)) = (tile_range(origin.0, width), tile_range(origin.1, height));
        let near = move |&(tx, ty): &(i64, i64)| {
            (vx0 - 1..=vx1 + 1).contains(&tx) && (vy0 - 1..=vy1 + 1).contains(&ty)
        };
        if self.keep_bytes == 0 {
            self.evict(near);
        }
        let span = |from: i32, length: i32, origin: i32, first: i64, last: i64| {
            let size = TILE as i64;
            let start = (i64::from(from) - i64::from(origin)).div_euclid(size);
            let end = (i64::from(from + length.max(1)) - 1 - i64::from(origin)).div_euclid(size);
            (start.max(first), end.min(last))
        };
        let (x0, x1) = span(ax, aw, origin.0, vx0, vx1);
        let (y0, y1) = span(ay, ah, origin.1, vy0, vy1);
        if aw <= 0 || ah <= 0 || x0 > x1 || y0 > y1 {
            return true;
        }
        let mut missing: Vec<(i64, i64)> = (y0..=y1)
            .flat_map(|ty| (x0..=x1).map(move |tx| (tx, ty)))
            .filter(|at| !self.tiles.contains_key(at))
            .collect();
        let size = TILE as i64;
        // Nearest the middle of the area first, so the eye's place fills
        // in before the edges.
        let middle = (
            (i64::from(ax) + i64::from(aw) / 2 - i64::from(origin.0)) as f64 / size as f64 - 0.5,
            (i64::from(ay) + i64::from(ah) / 2 - i64::from(origin.1)) as f64 / size as f64 - 0.5,
        );
        let distance = |&(tx, ty): &(i64, i64)| {
            let (dx, dy) = (tx as f64 - middle.0, ty as f64 - middle.1);
            dx * dx + dy * dy
        };
        missing.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        // Tiles a background thread is painting already are left to it.
        let busy = self.painter.as_ref().map(Painter::busy).unwrap_or_default();
        missing.retain(|at| !busy.contains(at));
        let now = self.paintable(missing.len());
        let started = Instant::now();
        let painted = paint_tiles(&missing[..now], &paint);
        if now > 0 {
            self.tile_cost = Some(started.elapsed() / now as u32);
        }
        for (at, tile) in painted {
            self.keep(at, tile);
        }
        if now < missing.len() || self.painter.is_some() {
            let generation = self.generation;
            let waker = self.waker.clone();
            let painter = self.painter.get_or_insert_with(|| Painter::new(waker));
            painter.request(generation, Arc::new(paint), &missing[now..]);
        }
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let x = (origin.0 as i64 + tx * size) as i32;
                let y = (origin.1 as i64 + ty * size) as i32;
                match self.tiles.get_mut(&(tx, ty)) {
                    Some(kept) => {
                        kept.shown = self.clock;
                        canvas.draw_tile(x, y, &kept.tile);
                    }
                    None => canvas.fill_rect(x, y, TILE as i32, TILE as i32, self.ground),
                }
            }
        }
        if self.keep_bytes > 0 {
            self.evict(near);
        }
        now == missing.len() && busy.is_empty()
    }

    /// Keeps `tile`, just painted, at `at`.
    fn keep(&mut self, at: (i64, i64), mut tile: Tile) {
        tile.id = NEXT_TILE_ID.fetch_add(1, Ordering::Relaxed);
        self.ground = tile.ground;
        self.bytes += tile.bytes();
        let kept = Kept {
            tile: Rc::new(tile),
            shown: 0,
        };
        if let Some(old) = self.tiles.insert(at, kept) {
            self.bytes -= old.tile.bytes();
        }
    }

    /// Keeps the tiles background threads have painted since the last
    /// frame, for the current key.
    fn take_painted(&mut self) {
        let Some(painter) = &self.painter else {
            return;
        };
        let done: Vec<Painted> = painter.results.try_iter().collect();
        for painted in done {
            if painted.generation == self.generation {
                self.keep(painted.at, painted.tile);
            }
        }
    }

    /// How many of `missing` new tiles to paint now: all of them with no
    /// budget, or for a first screenful; else as many as the budget
    /// allows at the last cost of a tile, which may be none: the rest
    /// are painted in the background.
    fn paintable(&self, missing: usize) -> usize {
        // The browser build has no background threads: every tile is
        // painted in the frame that needs it.
        if cfg!(target_arch = "wasm32") {
            return missing;
        }
        let (Some(budget), Some(cost)) = (self.paint_budget, self.tile_cost) else {
            return missing;
        };
        if self.tiles.is_empty() {
            return missing;
        }
        let affordable = (budget.as_secs_f64() / cost.as_secs_f64().max(1e-6)) as usize;
        missing.min(affordable)
    }

    /// Drops tiles not `near` the view: all of them, or with a
    /// `keep_bytes` allowance, those shown longest ago until the rest fit
    /// in it.
    fn evict(&mut self, near: impl Fn(&(i64, i64)) -> bool) {
        if self.keep_bytes == 0 {
            self.tiles.retain(|at, _| near(at));
            self.bytes = self.tiles.values().map(|k| k.tile.bytes()).sum();
            return;
        }
        if self.bytes <= self.keep_bytes {
            return;
        }
        let mut far: Vec<((i64, i64), u64)> = self
            .tiles
            .iter()
            .filter(|(at, _)| !near(at))
            .map(|(at, kept)| (*at, kept.shown))
            .collect();
        far.sort_unstable_by_key(|&(_, shown)| shown);
        for (at, _) in far {
            if self.bytes <= self.keep_bytes {
                break;
            }
            if let Some(kept) = self.tiles.remove(&at) {
                self.bytes -= kept.tile.bytes();
            }
        }
    }

    /// What is called when a background thread has painted a tile.
    pub fn waker(&self) -> Option<Waker> {
        self.waker.clone()
    }

    /// How many tiles are kept.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.tiles.len()
    }
}

/// Most threads painting tiles at once.
const MAX_THREADS: usize = 8;

/// A tile painted on a background thread.
struct Painted {
    generation: u64,
    at: (i64, i64),
    tile: Tile,
}

/// What the background threads share: the tiles to paint, nearest
/// first, how to paint them, and those being painted now.
#[derive(Default)]
struct Queue {
    jobs: VecDeque<(i64, i64)>,
    paint: Option<(u64, Paint)>,
    busy: HashSet<(i64, i64)>,
    closed: bool,
}

/// Threads that paint tiles in the background, kept while the map
/// shows, and stopped when it is dropped.
struct Painter {
    shared: Arc<(Mutex<Queue>, Condvar)>,
    results: Receiver<Painted>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for Painter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Painter")
            .field("workers", &self.workers.len())
            .finish()
    }
}

impl Painter {
    fn new(waker: Option<Waker>) -> Self {
        let shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let (send, results) = mpsc::channel();
        // One core is left for the frames themselves.
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .saturating_sub(1)
            .clamp(1, MAX_THREADS);
        let workers = (0..threads)
            .map(|_| {
                let (shared, send, waker) = (shared.clone(), send.clone(), waker.clone());
                std::thread::spawn(move || paint_queued(&shared, &send, waker.as_ref()))
            })
            .collect();
        Self {
            shared,
            results,
            workers,
        }
    }

    /// The tiles being painted now.
    fn busy(&self) -> HashSet<(i64, i64)> {
        self.shared.0.lock().expect("painter lock").busy.clone()
    }

    /// Replaces the queue with `tiles`, nearest first, painted with
    /// `paint` for key `generation`: tiles asked for before and no
    /// longer missing are not painted.
    fn request(&self, generation: u64, paint: Paint, tiles: &[(i64, i64)]) {
        let (lock, ready) = &*self.shared;
        let mut queue = lock.lock().expect("painter lock");
        queue.jobs = tiles.iter().copied().collect();
        queue.paint = Some((generation, paint));
        ready.notify_all();
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        let (lock, ready) = &*self.shared;
        lock.lock().expect("painter lock").closed = true;
        ready.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// A background thread's loop: paints queued tiles until the painter
/// is dropped.
fn paint_queued(shared: &(Mutex<Queue>, Condvar), send: &Sender<Painted>, waker: Option<&Waker>) {
    let (lock, ready) = shared;
    let mut pixels = vec![0; TILE * TILE];
    loop {
        let (at, generation, paint) = {
            let mut queue = lock.lock().expect("painter lock");
            loop {
                if queue.closed {
                    return;
                }
                if let (Some(at), Some((generation, paint))) =
                    (queue.jobs.front().copied(), queue.paint.clone())
                {
                    queue.jobs.pop_front();
                    queue.busy.insert(at);
                    break (at, generation, paint);
                }
                queue = ready.wait(queue).expect("painter lock");
            }
        };
        pixels.fill(0);
        let size = TILE as i64;
        let origin = ((-at.0 * size) as i32, (-at.1 * size) as i32);
        paint(&mut Canvas::new(&mut pixels, TILE, TILE), origin);
        let tile = Tile::new(0, TILE, &pixels);
        let sent = send.send(Painted {
            generation,
            at,
            tile,
        });
        lock.lock().expect("painter lock").busy.remove(&at);
        if sent.is_err() {
            return;
        }
        if let Some(wake) = waker {
            wake();
        }
    }
}

/// Paints the tiles at `coords` with `paint`, side by side on as many
/// threads as there are cores (a fast pan or a new background brings in
/// a whole row or screen of them at once, each costly to work out).
///
/// Each thread paints into one buffer of full pixels, reused tile after
/// tile, and keeps each tile in its palette as it goes: a screenful of
/// new tiles never holds more than a buffer a thread at full size. The
/// tiles' ids are left for the caller to give.
fn paint_tiles<P>(coords: &[(i64, i64)], paint: &P) -> Vec<((i64, i64), Tile)>
where
    P: Fn(&mut Canvas, (i32, i32)) + Sync,
{
    let size = TILE as i64;
    let some = |chunk: &[(i64, i64)]| {
        let mut pixels = vec![0; TILE * TILE];
        let mut tiles = Vec::with_capacity(chunk.len());
        for &(tx, ty) in chunk {
            pixels.fill(0);
            let origin = ((-tx * size) as i32, (-ty * size) as i32);
            paint(&mut Canvas::new(&mut pixels, TILE, TILE), origin);
            tiles.push(((tx, ty), Tile::new(0, TILE, &pixels)));
        }
        tiles
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = cores.min(MAX_THREADS).min(coords.len());
    if threads <= 1 {
        return some(coords);
    }
    let some = &some;
    std::thread::scope(|scope| {
        let workers: Vec<_> = coords
            .chunks(coords.len().div_ceil(threads))
            .map(|chunk| scope.spawn(move || some(chunk)))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("a tile painter panicked"))
            .collect()
    })
}

/// The first and last tile, along one axis, of a window `pixels` long
/// whose canvas origin is at `origin`.
fn tile_range(origin: i32, pixels: usize) -> (i64, i64) {
    let size = TILE as i64;
    let first = (-(origin as i64)).div_euclid(size);
    let last = (pixels.max(1) as i64 - 1 - origin as i64).div_euclid(size);
    (first, last)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A background that is a function of canvas position.
    fn pattern(canvas: &mut Canvas, origin: (i32, i32)) {
        let (w, h) = canvas.size();
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (cx, cy) = (x - origin.0, y - origin.1);
                let color = (cx.rem_euclid(97) * 7 + cy.rem_euclid(89) * 13) as u32;
                canvas.fill_rect(x, y, 1, 1, color);
            }
        }
    }

    #[test]
    fn tiles_keep_few_colors_as_indices_and_many_as_they_are() {
        let few: Vec<u32> = (0..16).map(|i| [7, 9, 0x00ab_cdef][i % 3]).collect();
        let tile = Tile::new(1, 4, &few);
        assert!(matches!(tile.pixels, Pixels::Indexed { .. }));
        let many: Vec<u32> = (0..400).collect();
        let big = Tile::new(2, 20, &many);
        assert!(matches!(big.pixels, Pixels::Full(_)));
        for (tile, pixels) in [(&tile, &few), (&big, &many)] {
            assert!((0..pixels.len()).all(|i| tile.pixel(i) == pixels[i]));
            let mut row = [0; 3];
            tile.copy_row(5, &mut row);
            assert_eq!(row, pixels[5..8]);
        }
        assert_eq!(tile.rgba()[8..12], [0xab, 0xcd, 0xef, 0xff]);
    }

    #[test]
    fn tiles_show_the_background_as_drawn_straight_onto_the_window() {
        let (w, h) = (300, 270);
        let mut backdrop = Backdrop::default();
        for origin in [(0, 0), (-1000, 37), (513, -258)] {
            let mut direct = vec![0; w * h];
            pattern(&mut Canvas::new(&mut direct, w, h), origin);
            let mut tiled = vec![0; w * h];
            backdrop.draw(&mut Canvas::new(&mut tiled, w, h), 1, origin, pattern);
            assert!(direct == tiled, "at {origin:?}");
        }
    }

    #[test]
    fn panning_draws_only_new_tiles_and_drops_far_ones() {
        let (w, h) = (300, 200);
        let mut backdrop = Backdrop::default();
        let mut pixels = vec![0; w * h];
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut draw = |backdrop: &mut Backdrop<u8>, origin, key| {
            let mut canvas = Canvas::new(&mut pixels, w, h);
            let counted = count.clone();
            backdrop.draw(&mut canvas, key, origin, move |c, o| {
                counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                pattern(c, o);
            });
            count.load(std::sync::atomic::Ordering::Relaxed)
        };
        let first = draw(&mut backdrop, (0, 0), 1);
        assert_eq!(first, 2, "two tiles across, one down");
        let panned = draw(&mut backdrop, (-5, -60), 1);
        assert_eq!(panned - first, 2, "a row below came into view");
        assert_eq!(draw(&mut backdrop, (-5, -60), 1), panned, "nothing new");
        let far = draw(&mut backdrop, (-100_000, 0), 1);
        assert_eq!(backdrop.len(), 2, "only the tiles in view are kept");
        assert_eq!(
            draw(&mut backdrop, (-100_000, 0), 2) - far,
            2,
            "a new key draws again"
        );
    }

    #[test]
    fn the_maps_backdrop_keeps_tiles_out_of_view_up_to_its_allowance() {
        let (w, h) = (300, 200);
        let mut pixels = vec![0; w * h];
        let mut backdrop = Backdrop::for_map(None);
        backdrop.paint_budget = None;
        let mut draw = |backdrop: &mut Backdrop<u8>, origin| {
            backdrop.draw(&mut Canvas::new(&mut pixels, w, h), 1, origin, pattern)
        };
        draw(&mut backdrop, (0, 0));
        draw(&mut backdrop, (-100_000, 0));
        assert_eq!(backdrop.len(), 4, "the first view's tiles are kept");
        assert!(backdrop.tiles.contains_key(&(0, 0)));
        // With room for three tiles, the one shown longest ago goes first.
        let tile = backdrop.tiles[&(0, 0)].tile.bytes();
        backdrop.keep_bytes = 3 * tile;
        draw(&mut backdrop, (-100_000, 0));
        assert_eq!(backdrop.len(), 3);
        draw(&mut backdrop, (-200_000, 0));
        assert_eq!(backdrop.len(), 3, "never fewer than those in view");
        assert!(backdrop.tiles.contains_key(&(781, 0)), "in view");
        assert!(backdrop.tiles.contains_key(&(782, 0)), "in view");
        let kept = |at| backdrop.tiles.contains_key(&at);
        assert!(kept((390, 0)) || kept((391, 0)), "shown last");
        assert!(!kept((0, 0)) && !kept((1, 0)), "shown longest ago");
        assert_eq!(backdrop.bytes, 3 * tile);
    }

    #[test]
    fn tiles_over_the_paint_budget_are_painted_in_the_background() {
        let (w, h) = (600, 600);
        let mut pixels = vec![0; w * h];
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = woken.clone();
        let waker: Waker = Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        let mut backdrop = Backdrop::for_map(Some(waker));
        backdrop.paint_budget = Some(Duration::ZERO);
        let slow = |c: &mut Canvas, o: (i32, i32)| {
            std::thread::sleep(Duration::from_millis(5));
            pattern(c, o);
        };
        let mut draw = |backdrop: &mut Backdrop<u8>, origin| {
            backdrop.draw(&mut Canvas::new(&mut pixels, w, h), 1, origin, slow)
        };
        assert!(
            draw(&mut backdrop, (0, 0)),
            "a first screenful is painted whole"
        );
        // Far away: nothing kept there, and no time to paint it all now.
        let complete = draw(&mut backdrop, (-100_000, -100_000));
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        if threads < 16 {
            assert!(!complete, "the rest shows the ground for now");
        }
        let started = Instant::now();
        while !draw(&mut backdrop, (-100_000, -100_000)) {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "never filled in"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(woken.load(Ordering::Relaxed) > 0, "a frame was asked for");
        let mut direct = vec![0; w * h];
        pattern(&mut Canvas::new(&mut direct, w, h), (-100_000, -100_000));
        assert!(pixels == direct, "the same as painted in the frame");
    }

    #[test]
    fn tiles_of_different_backdrops_never_share_an_id() {
        let (w, h) = (600, 300);
        let mut pixels = vec![0; w * h];
        let (mut map, mut group) = (Backdrop::default(), Backdrop::default());
        let mut ids = Vec::new();
        for backdrop in [&mut map, &mut group] {
            backdrop.draw(&mut Canvas::new(&mut pixels, w, h), 1u8, (0, 0), pattern);
            ids.extend(backdrop.tiles.values().map(|k| k.tile.id));
        }
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "the GPU keeps textures by id");
    }

    #[test]
    fn a_screenful_of_new_tiles_is_painted_on_threads_into_palettes() {
        let coords: Vec<(i64, i64)> = (0..12).map(|i| (i % 4, i / 4)).collect();
        let tiles = paint_tiles(&coords, &pattern);
        assert_eq!(tiles.len(), coords.len());
        for ((at, tile), want) in tiles.iter().zip(&coords) {
            assert_eq!(at, want, "in order");
            let mut alone = vec![0; TILE * TILE];
            let origin = ((-at.0 * TILE as i64) as i32, (-at.1 * TILE as i64) as i32);
            pattern(&mut Canvas::new(&mut alone, TILE, TILE), origin);
            assert!((0..TILE * TILE).all(|i| tile.pixel(i) == alone[i]));
        }
    }
}
