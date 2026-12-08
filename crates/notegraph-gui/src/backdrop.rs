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

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::canvas::Canvas;

/// Side of a tile, in physical pixels.
pub const TILE: usize = 256;

/// A square of background, `size` pixels across.
#[derive(Debug)]
pub struct Tile {
    /// Unique for the life of the process: the GPU renderer keeps one
    /// texture per id.
    pub id: u64,
    pub size: usize,
    pixels: Pixels,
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
        Self {
            id,
            size,
            pixels: index(pixels).unwrap_or_else(|| Pixels::Full(pixels.to_vec())),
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
#[derive(Debug)]
pub struct Backdrop<K> {
    key: Option<K>,
    tiles: HashMap<(i64, i64), Rc<Tile>>,
}

/// The id the next tile drawn gets: one counter for every backdrop (the
/// map's and groups'), as the GPU renderer keeps textures by tile id.
static NEXT_TILE_ID: AtomicU64 = AtomicU64::new(1);

impl<K> Default for Backdrop<K> {
    fn default() -> Self {
        Self {
            key: None,
            tiles: HashMap::new(),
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
        paint: impl Fn(&mut Canvas, (i32, i32)) + Sync,
    ) {
        let (width, height) = canvas.size();
        self.draw_within(
            canvas,
            key,
            origin,
            (0, 0, width as i32, height as i32),
            paint,
        );
    }

    /// Draws the background `key` names, its canvas origin at screen
    /// position `origin`, over the tiles that meet `area` (`x`, `y`, width
    /// and height, on screen); the canvas's clip cuts it to shape.
    /// `paint(tile_canvas, origin)` draws the background onto a tile's
    /// canvas with the canvas origin at `origin` in it; it is called only
    /// for tiles not drawn before.
    pub fn draw_within(
        &mut self,
        canvas: &mut Canvas,
        key: K,
        origin: (i32, i32),
        (ax, ay, aw, ah): (i32, i32, i32, i32),
        paint: impl Fn(&mut Canvas, (i32, i32)) + Sync,
    ) {
        if self.key.as_ref() != Some(&key) {
            self.tiles.clear();
            self.key = Some(key);
        }
        let (width, height) = canvas.size();
        let ((vx0, vx1), (vy0, vy1)) = (tile_range(origin.0, width), tile_range(origin.1, height));
        // Tiles out of view, beyond a tile's margin, are dropped.
        self.tiles.retain(|&(tx, ty), _| {
            (vx0 - 1..=vx1 + 1).contains(&tx) && (vy0 - 1..=vy1 + 1).contains(&ty)
        });
        let span = |from: i32, length: i32, origin: i32, first: i64, last: i64| {
            let size = TILE as i64;
            let start = (i64::from(from) - i64::from(origin)).div_euclid(size);
            let end = (i64::from(from + length.max(1)) - 1 - i64::from(origin)).div_euclid(size);
            (start.max(first), end.min(last))
        };
        let (x0, x1) = span(ax, aw, origin.0, vx0, vx1);
        let (y0, y1) = span(ay, ah, origin.1, vy0, vy1);
        if aw <= 0 || ah <= 0 || x0 > x1 || y0 > y1 {
            return;
        }
        let missing: Vec<(i64, i64)> = (y0..=y1)
            .flat_map(|ty| (x0..=x1).map(move |tx| (tx, ty)))
            .filter(|at| !self.tiles.contains_key(at))
            .collect();
        for (at, mut tile) in paint_tiles(&missing, &paint) {
            tile.id = NEXT_TILE_ID.fetch_add(1, Ordering::Relaxed);
            self.tiles.insert(at, Rc::new(tile));
        }
        let size = TILE as i64;
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let tile = &self.tiles[&(tx, ty)];
                let x = origin.0 as i64 + tx * size;
                let y = origin.1 as i64 + ty * size;
                canvas.draw_tile(x as i32, y as i32, tile);
            }
        }
    }

    /// How many tiles are kept.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.tiles.len()
    }
}

/// Most threads painting tiles at once.
const MAX_THREADS: usize = 8;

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
        let count = std::sync::atomic::AtomicUsize::new(0);
        let mut draw = |backdrop: &mut Backdrop<u8>, origin, key| {
            let mut canvas = Canvas::new(&mut pixels, w, h);
            backdrop.draw(&mut canvas, key, origin, |c, o| {
                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
    fn tiles_of_different_backdrops_never_share_an_id() {
        let (w, h) = (600, 300);
        let mut pixels = vec![0; w * h];
        let (mut map, mut group) = (Backdrop::default(), Backdrop::default());
        let mut ids = Vec::new();
        for backdrop in [&mut map, &mut group] {
            backdrop.draw(&mut Canvas::new(&mut pixels, w, h), 1u8, (0, 0), pattern);
            ids.extend(backdrop.tiles.values().map(|t| t.id));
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
