//! Optional GPU rendering: replays a frame's [`Recording`] with OpenGL ES
//! 2.0 through EGL, instead of drawing it on the CPU.
//!
//! libEGL and the GL library are loaded at runtime, and only when the
//! `gpu_rendering` setting is on, so software rendering pays nothing for
//! this module but binary size.
//!
//! Rectangles are opaque quads. Glyphs blend each color channel through
//! its own coverage, `dst * (1 - m) + color * m`, which plain GLES 2.0
//! blending cannot do in one draw, so each run of glyphs is drawn twice:
//! once to darken the destination by the coverage, once to add the color.
//! Inversions are white quads blended as `1 - dst`. Tiles (the map's
//! background) are textures uploaded the first time a tile is drawn and
//! kept until a frame no longer uses it, so panning uploads only tiles
//! newly in view.

use std::collections::HashMap;
use std::error::Error;
use std::ffi::CString;
use std::num::NonZeroU32;

use glow::HasContext;
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{
    ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext, Version,
};
use glutin::display::{Display, DisplayApiPreference, GlDisplay};
use glutin::surface::{GlSurface, Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

use crate::backdrop::Tile;
use crate::canvas::{Op, Recording, Rgb, ATLAS_WIDTH};

const VERTEX_SHADER: &str = "#version 100
attribute vec2 a_pos;
attribute vec2 a_uv;
attribute vec3 a_color;
uniform vec2 u_size;
varying vec2 v_uv;
varying vec3 v_color;
void main() {
    vec2 ndc = a_pos / u_size * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    v_uv = a_uv;
    v_color = a_color;
}
";

/// `u_pass` 0: the solid color. 1: the coverage (to darken by). 2: the
/// color times the coverage (to add). 3: the tile's color.
const FRAGMENT_SHADER: &str = "#version 100
precision mediump float;
uniform sampler2D u_atlas;
uniform sampler2D u_tile;
uniform int u_pass;
varying vec2 v_uv;
varying vec3 v_color;
void main() {
    if (u_pass == 0) {
        gl_FragColor = vec4(v_color, 1.0);
    } else if (u_pass == 3) {
        gl_FragColor = vec4(texture2D(u_tile, v_uv).rgb, 1.0);
    } else {
        vec3 m = texture2D(u_atlas, v_uv).rgb;
        gl_FragColor = vec4(u_pass == 1 ? m : v_color * m, 1.0);
    }
}
";

/// Floats per vertex: position, atlas coordinates, color.
const VERTEX_FLOATS: usize = 7;

/// How a run of quads is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Fill,
    Glyph,
    Invert,
    Tile,
}

/// The window's GL surface and everything needed to draw on it.
pub struct GpuSurface {
    // Field order is drop order: GL objects go with the context.
    gl: glow::Context,
    program: glow::Program,
    buffer: glow::Buffer,
    atlas: glow::Texture,
    /// A texture for each tile drawn last frame, by tile id.
    tiles: HashMap<u64, glow::Texture>,
    size_uniform: Option<glow::UniformLocation>,
    pass_uniform: Option<glow::UniformLocation>,
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
    /// Vertex data, kept between frames to reuse its allocation.
    vertices: Vec<f32>,
}

impl GpuSurface {
    /// Creates a GLES 2.0 context for `window` and makes it current.
    pub fn new(window: &Window) -> Result<Self, Box<dyn Error>> {
        let size = window.inner_size();
        let raw_display = window.display_handle()?.as_raw();
        let raw_window = window.window_handle()?.as_raw();
        // SAFETY: the display handle comes from the live window, whose
        // event loop outlives this surface (the GUI is dropped in
        // `exiting`).
        let display = unsafe { Display::new(raw_display, DisplayApiPreference::Egl)? };
        let template = ConfigTemplateBuilder::new()
            .compatible_with_native_window(raw_window)
            .build();
        // SAFETY: as above.
        let config = unsafe { display.find_configs(template)? }
            .reduce(|best, config| {
                // Fewest samples: no multisampling is needed.
                if config.num_samples() < best.num_samples() {
                    config
                } else {
                    best
                }
            })
            .ok_or("no EGL configuration")?;
        let context_attributes = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(Some(Version::new(2, 0))))
            .build(Some(raw_window));
        // SAFETY: as above.
        let context = unsafe { display.create_context(&config, &context_attributes)? };
        let surface_attributes = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            raw_window,
            NonZeroU32::new(size.width).unwrap_or(NonZeroU32::MIN),
            NonZeroU32::new(size.height).unwrap_or(NonZeroU32::MIN),
        );
        // SAFETY: the window outlives the surface: both live in `Gui`,
        // where this surface is declared first and so dropped first.
        let surface = unsafe { display.create_window_surface(&config, &surface_attributes)? };
        let context = context.make_current(&surface)?;
        // Never block the event loop waiting for the compositor.
        let _ = surface.set_swap_interval(&context, SwapInterval::DontWait);
        // SAFETY: the context is current on this thread.
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                let name = CString::new(name).expect("GL names have no NUL");
                display.get_proc_address(&name)
            })
        };
        // SAFETY: the context is current; every object is used with it.
        unsafe { Self::with_objects(gl, surface, context) }
    }

    /// Compiles the shaders and creates the buffer and atlas texture.
    unsafe fn with_objects(
        gl: glow::Context,
        surface: Surface<WindowSurface>,
        context: PossiblyCurrentContext,
    ) -> Result<Self, Box<dyn Error>> {
        let program = gl.create_program()?;
        for (kind, source) in [
            (glow::VERTEX_SHADER, VERTEX_SHADER),
            (glow::FRAGMENT_SHADER, FRAGMENT_SHADER),
        ] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader).into());
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        for (index, name) in ["a_pos", "a_uv", "a_color"].into_iter().enumerate() {
            gl.bind_attrib_location(program, index as u32, name);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program).into());
        }
        gl.use_program(Some(program));
        let size_uniform = gl.get_uniform_location(program, "u_size");
        let pass_uniform = gl.get_uniform_location(program, "u_pass");
        let atlas_uniform = gl.get_uniform_location(program, "u_atlas");
        gl.uniform_1_i32(atlas_uniform.as_ref(), 0);
        let tile_uniform = gl.get_uniform_location(program, "u_tile");
        gl.uniform_1_i32(tile_uniform.as_ref(), 1);

        let buffer = gl.create_buffer()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
        let stride = (VERTEX_FLOATS * 4) as i32;
        for (index, (offset, count)) in [(0, 2), (2, 2), (4, 3)].into_iter().enumerate() {
            gl.enable_vertex_attrib_array(index as u32);
            gl.vertex_attrib_pointer_f32(
                index as u32,
                count,
                glow::FLOAT,
                false,
                stride,
                offset * 4,
            );
        }

        // The atlas on unit 0, tiles on unit 1.
        gl.active_texture(glow::TEXTURE0);
        let atlas = new_texture(&gl)?;
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.disable(glow::DEPTH_TEST);
        Ok(Self {
            gl,
            program,
            buffer,
            atlas,
            tiles: HashMap::new(),
            size_uniform,
            pass_uniform,
            surface,
            context,
            vertices: Vec::new(),
        })
    }

    /// Draws `recording` and shows it.
    pub fn present(&mut self, recording: &Recording) -> Result<(), Box<dyn Error>> {
        let (Some(width), Some(height)) = (
            NonZeroU32::new(recording.width as u32),
            NonZeroU32::new(recording.height as u32),
        ) else {
            return Ok(());
        };
        self.surface.resize(&self.context, width, height);
        let gl = &self.gl;
        // SAFETY: the context is current and owns every object used.
        unsafe {
            gl.viewport(0, 0, width.get() as i32, height.get() as i32);
            gl.uniform_2_f32(
                self.size_uniform.as_ref(),
                recording.width as f32,
                recording.height as f32,
            );
            if recording.atlas_height > 0 {
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA as i32,
                    ATLAS_WIDTH as i32,
                    recording.atlas_height as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&recording.atlas)),
                );
            }
        }
        let atlas_size = (ATLAS_WIDTH as f32, recording.atlas_height.max(1) as f32);
        for (kind, ops) in runs(&recording.ops) {
            self.vertices.clear();
            if kind == Kind::Tile {
                for op in ops {
                    self.draw_tile(op, &recording.tiles)?;
                }
                continue;
            }
            for op in ops {
                push_quad(&mut self.vertices, op, atlas_size);
            }
            let count = (self.vertices.len() / VERTEX_FLOATS) as i32;
            let gl = &self.gl;
            // SAFETY: as above.
            unsafe {
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    as_bytes(&self.vertices),
                    glow::STREAM_DRAW,
                );
                match kind {
                    Kind::Fill => {
                        gl.disable(glow::BLEND);
                        gl.uniform_1_i32(self.pass_uniform.as_ref(), 0);
                        gl.draw_arrays(glow::TRIANGLES, 0, count);
                    }
                    Kind::Glyph => {
                        gl.enable(glow::BLEND);
                        gl.blend_func(glow::ZERO, glow::ONE_MINUS_SRC_COLOR);
                        gl.uniform_1_i32(self.pass_uniform.as_ref(), 1);
                        gl.draw_arrays(glow::TRIANGLES, 0, count);
                        gl.blend_func(glow::ONE, glow::ONE);
                        gl.uniform_1_i32(self.pass_uniform.as_ref(), 2);
                        gl.draw_arrays(glow::TRIANGLES, 0, count);
                    }
                    Kind::Invert => {
                        // White, blended as 1 - dst.
                        gl.enable(glow::BLEND);
                        gl.blend_func(glow::ONE_MINUS_DST_COLOR, glow::ZERO);
                        gl.uniform_1_i32(self.pass_uniform.as_ref(), 0);
                        gl.draw_arrays(glow::TRIANGLES, 0, count);
                    }
                    Kind::Tile => unreachable!("drawn above"),
                }
            }
        }
        self.forget_tiles(recording);
        self.surface.swap_buffers(&self.context)?;
        Ok(())
    }

    /// Frees the textures of tiles `recording` did not draw.
    fn forget_tiles(&mut self, recording: &Recording) {
        if self.tiles.len() == recording.tiles.len() {
            return;
        }
        let gl = &self.gl;
        self.tiles.retain(|id, texture| {
            let used = recording.tiles.iter().any(|t| t.id == *id);
            if !used {
                // SAFETY: the context is current; the texture is its own.
                unsafe { gl.delete_texture(*texture) };
            }
            used
        });
    }

    /// Draws an [`Op::Tile`], uploading its tile first if it has no
    /// texture yet.
    fn draw_tile(&mut self, op: &Op, tiles: &[std::rc::Rc<Tile>]) -> Result<(), Box<dyn Error>> {
        let Op::Tile { tile, .. } = *op else {
            return Ok(());
        };
        let Some(tile) = tiles.get(tile) else {
            return Ok(());
        };
        let gl = &self.gl;
        // SAFETY: the context is current and owns every object used.
        unsafe {
            gl.active_texture(glow::TEXTURE1);
            match self.tiles.get(&tile.id) {
                Some(&texture) => gl.bind_texture(glow::TEXTURE_2D, Some(texture)),
                None => {
                    let texture = new_texture(gl)?;
                    let size = tile.size as i32;
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA as i32,
                        size,
                        size,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(Some(&tile.rgba())),
                    );
                    self.tiles.insert(tile.id, texture);
                }
            }
        }
        self.vertices.clear();
        let size = tile.size as f32;
        push_quad(&mut self.vertices, op, (size, size));
        let gl = &self.gl;
        // SAFETY: as above.
        unsafe {
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                as_bytes(&self.vertices),
                glow::STREAM_DRAW,
            );
            gl.disable(glow::BLEND);
            gl.uniform_1_i32(self.pass_uniform.as_ref(), 3);
            gl.draw_arrays(glow::TRIANGLES, 0, 6);
        }
        Ok(())
    }
}

/// A new texture, bound to the active unit, sampled nearest: its pixels
/// are drawn as they are.
///
/// # Safety
///
/// `gl`'s context must be current.
unsafe fn new_texture(gl: &glow::Context) -> Result<glow::Texture, String> {
    let texture = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
    for (parameter, value) in [
        (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
        (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
    ] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
    }
    Ok(texture)
}

impl Drop for GpuSurface {
    fn drop(&mut self) {
        // SAFETY: the context is still current; the objects are its own.
        unsafe {
            self.gl.delete_program(self.program);
            self.gl.delete_buffer(self.buffer);
            self.gl.delete_texture(self.atlas);
            for texture in self.tiles.values() {
                self.gl.delete_texture(*texture);
            }
        }
    }
}

/// Splits `ops` into runs of the same kind, in order.
fn runs(ops: &[Op]) -> impl Iterator<Item = (Kind, &[Op])> {
    ops.chunk_by(|a, b| kind_of(a) == kind_of(b))
        .map(|run| (kind_of(&run[0]), run))
}

fn kind_of(op: &Op) -> Kind {
    match op {
        Op::Fill { .. } => Kind::Fill,
        Op::Glyph { .. } => Kind::Glyph,
        Op::Invert { .. } => Kind::Invert,
        Op::Tile { .. } => Kind::Tile,
    }
}

/// Appends the two triangles of `op`'s quad. Texture coordinates are
/// normalized by `texture_size`: the atlas's, or a tile's.
fn push_quad(vertices: &mut Vec<f32>, op: &Op, texture_size: (f32, f32)) {
    let (rect, uv, color) = match *op {
        Op::Fill { rect, color } => (rect, [0.0; 4], color),
        Op::Glyph { rect, uv, color } => (rect, uv.map(|v| v as f32), color),
        Op::Invert { rect } => (rect, [0.0; 4], 0x00ff_ffff),
        Op::Tile { rect, uv, .. } => {
            let [x0, y0, x1, y1] = rect;
            let [u, v] = uv;
            (rect, [u, v, u + x1 - x0, v + y1 - y0].map(|v| v as f32), 0)
        }
    };
    let atlas_size = texture_size;
    let [x0, y0, x1, y1] = rect.map(|v| v as f32);
    let [u0, v0, u1, v1] = uv;
    let (u0, u1) = (u0 / atlas_size.0, u1 / atlas_size.0);
    let (v0, v1) = (v0 / atlas_size.1, v1 / atlas_size.1);
    let [r, g, b] = channels(color);
    for (x, y, u, v) in [
        (x0, y0, u0, v0),
        (x1, y0, u1, v0),
        (x0, y1, u0, v1),
        (x0, y1, u0, v1),
        (x1, y0, u1, v0),
        (x1, y1, u1, v1),
    ] {
        vertices.extend_from_slice(&[x, y, u, v, r, g, b]);
    }
}

/// A packed color's channels, 0.0 to 1.0.
fn channels(color: Rgb) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 0xff) as f32 / 255.0)
}

fn as_bytes(floats: &[f32]) -> &[u8] {
    // SAFETY: any f32 is four initialized bytes, and u8 has no alignment.
    unsafe { std::slice::from_raw_parts(floats.as_ptr().cast(), std::mem::size_of_val(floats)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_group_neighbours_of_the_same_kind() {
        let fill = Op::Fill {
            rect: [0; 4],
            color: 0,
        };
        let glyph = Op::Glyph {
            rect: [0; 4],
            uv: [0; 4],
            color: 0,
        };
        let ops = [fill, fill, glyph, glyph, glyph, fill];
        let kinds: Vec<_> = runs(&ops).map(|(kind, run)| (kind, run.len())).collect();
        assert_eq!(kinds, [(Kind::Fill, 2), (Kind::Glyph, 3), (Kind::Fill, 1)]);
    }

    #[test]
    fn quads_are_two_triangles_with_normalized_atlas_coordinates() {
        let mut vertices = Vec::new();
        let op = Op::Glyph {
            rect: [1, 2, 3, 4],
            uv: [5, 6, 7, 8],
            color: 0xff0000,
        };
        push_quad(&mut vertices, &op, (10.0, 20.0));
        assert_eq!(vertices.len(), 6 * VERTEX_FLOATS);
        assert_eq!(
            vertices[..VERTEX_FLOATS],
            [1.0, 2.0, 0.5, 0.3, 1.0, 0.0, 0.0]
        );
        let last = &vertices[5 * VERTEX_FLOATS..];
        assert_eq!(last, [3.0, 4.0, 0.7, 0.4, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn tiles_map_their_rectangle_onto_their_texture() {
        let mut vertices = Vec::new();
        // The bottom right corner of a 4-pixel tile.
        let op = Op::Tile {
            rect: [10, 20, 13, 22],
            uv: [1, 2],
            tile: 0,
        };
        push_quad(&mut vertices, &op, (4.0, 4.0));
        let first = &vertices[..4];
        assert_eq!(first, [10.0, 20.0, 0.25, 0.5]);
        let last = &vertices[5 * VERTEX_FLOATS..5 * VERTEX_FLOATS + 4];
        assert_eq!(last, [13.0, 22.0, 1.0, 1.0]);
        let fill = Op::Fill {
            rect: [0, 0, 1, 1],
            color: 0,
        };
        let ops = [op, fill];
        let kinds: Vec<_> = runs(&ops).map(|(kind, _)| kind).collect();
        assert_eq!(kinds, [Kind::Tile, Kind::Fill]);
    }

    #[test]
    fn inversions_are_white_quads() {
        let mut vertices = Vec::new();
        push_quad(
            &mut vertices,
            &Op::Invert { rect: [0, 0, 1, 1] },
            (1.0, 1.0),
        );
        assert_eq!(vertices[4..VERTEX_FLOATS], [1.0, 1.0, 1.0]);
    }

    #[test]
    fn channels_unpack_a_color() {
        assert_eq!(channels(0x00ff_0033), [1.0, 0.0, 0.2]);
    }
}
