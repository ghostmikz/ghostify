//! Turns something the window can draw into a picture, sharper than the window shows it.
use super::*;
use eframe::egui_glow::{
    CallbackFn, Painter,
    glow::{self, HasContext},
};
use egui::{ColorImage, epaint::ClippedShape};

/// Filled in once the graphics card has drawn it.
pub type PictureSlot = Arc<Mutex<Option<Result<ColorImage, String>>>>;

/// Shapes to draw into a picture instead of the window.
struct Drawing {
    ctx: egui::Context,
    shapes: Vec<ClippedShape>,
    pixels_per_point: f32,
    size: [u32; 2],
}

impl Drawing {
    /// Lets `draw` paint on a layer outside the window, and takes what it painted.
    fn new(ui: &mut Ui, size: [u32; 2], draw: impl FnOnce(&mut Ui, Rect)) -> Self {
        let ctx = ui.ctx().clone();
        let pixels_per_point = ctx.pixels_per_point();
        let layer = egui::LayerId::new(egui::Order::Background, Id::unique("picture"));
        // A whole number of pixels, so that everything stays as sharp when it is moved back.
        let corner = Pos2::ZERO - Vec2::splat(8192.0 / pixels_per_point);
        let points = vec2(size[0] as f32, size[1] as f32) / pixels_per_point;
        let rect = Rect::from_min_size(corner, points);
        let mut hidden = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("picture")
                .layer_id(layer)
                .max_rect(rect),
        );
        hidden.set_clip_rect(rect);
        // The window around it may still be fading in.
        hidden.set_opacity(1.0);
        draw(&mut hidden, rect);
        let painted = ctx.graphics_mut(|layers| std::mem::take(layers.entry(layer)));
        let shapes = painted.all_entries().cloned().map(|mut entry| {
            entry.shape.translate(-corner.to_vec2());
            entry.clip_rect = entry.clip_rect.translate(-corner.to_vec2());
            entry
        });
        Self {
            shapes: shapes.collect(),
            ctx,
            pixels_per_point,
            size,
        }
    }

    /// `window` has the textures. Another painter draws with copies of them, because only one that
    /// belongs to nobody else can be told to draw.
    fn paint(&self, window: &Painter) -> Result<ColorImage, String> {
        let gl = window.gl();
        let primitives = self
            .ctx
            .tessellate(self.shapes.clone(), self.pixels_per_point);
        let mut painter = Painter::new(gl.clone(), "", None, false).map_err(|e| e.to_string())?;
        let [width, height] = self.size;
        // SAFETY: the window's graphics context is current while it paints.
        let picture = unsafe {
            let shown = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
            let result = self.copy_textures(window, &mut painter, &primitives);
            let picture = result.and_then(|()| {
                let target = Target::new(gl, self.size)?;
                gl.viewport(0, 0, width as i32, height as i32);
                gl.disable(glow::SCISSOR_TEST);
                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
                painter.paint_primitives(self.size, self.pixels_per_point, &primitives);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
                let pixels = read_pixels(gl, self.size);
                target.delete(gl);
                Ok(pixels)
            });
            gl.bind_framebuffer(glow::FRAMEBUFFER, shown);
            picture
        };
        painter.destroy();
        // The graphics card starts at the bottom.
        let row = width as usize * 4;
        let mut upright: Vec<u8> = picture?
            .chunks_exact(row)
            .rev()
            .flatten()
            .copied()
            .collect();
        for pixel in upright.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        Ok(ColorImage::from_rgba_premultiplied(
            [width as usize, height as usize],
            &upright,
        ))
    }

    /// # Safety
    /// The graphics context of both painters has to be current.
    unsafe fn copy_textures(
        &self,
        from: &Painter,
        to: &mut Painter,
        primitives: &[egui::ClippedPrimitive],
    ) -> Result<(), String> {
        let gl = from.gl();
        let used: HashSet<egui::TextureId> = primitives
            .iter()
            .filter_map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(mesh) => Some(mesh.texture_id),
                _ => None,
            })
            .collect();
        for id in used {
            let known = self.ctx.tex_manager().read().meta(id).cloned();
            let (Some(meta), Some(texture)) = (known, from.texture(id)) else {
                continue;
            };
            let size = meta.resolution.map(|side| side as u32);
            // SAFETY: the caller made the context current, and the texture is this big.
            let pixels = unsafe {
                let source = Target::around(gl, texture)?;
                let pixels = read_pixels(gl, size);
                gl.delete_framebuffer(source);
                pixels
            };
            let image = ColorImage::from_rgba_premultiplied(meta.resolution, &pixels);
            to.set_texture(id, &egui::epaint::ImageDelta::full(image, meta.options));
        }
        Ok(())
    }
}

/// Where the graphics card draws instead of on the screen.
struct Target {
    framebuffer: glow::Framebuffer,
    texture: glow::Texture,
}

impl Target {
    /// # Safety
    /// `gl` has to be current.
    unsafe fn new(gl: &glow::Context, [width, height]: [u32; 2]) -> Result<Self, String> {
        // SAFETY: the caller made the context current.
        unsafe {
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            let framebuffer = Self::around(gl, texture)?;
            Ok(Self {
                framebuffer,
                texture,
            })
        }
    }

    /// Makes reading and drawing go to `texture`.
    ///
    /// # Safety
    /// `gl` has to be current, and `texture` has to belong to it.
    unsafe fn around(
        gl: &glow::Context,
        texture: glow::Texture,
    ) -> Result<glow::Framebuffer, String> {
        // SAFETY: the caller made the context current.
        unsafe {
            let framebuffer = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                return Err("The graphics card can't draw into a picture".into());
            }
            Ok(framebuffer)
        }
    }

    /// # Safety
    /// `gl` has to be current.
    unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: the caller made the context current.
        unsafe {
            gl.delete_framebuffer(self.framebuffer);
            gl.delete_texture(self.texture);
        }
    }
}

/// Draws a picture of this many pixels with the next frame. `place` has to be on the screen.
pub fn take_picture(
    ui: &mut Ui,
    place: Rect,
    size: [u32; 2],
    draw: impl FnOnce(&mut Ui, Rect),
) -> PictureSlot {
    let drawing = Drawing::new(ui, size, draw);
    let result = PictureSlot::default();
    let slot = result.clone();
    ui.painter().add(egui::PaintCallback {
        rect: place,
        callback: Arc::new(CallbackFn::new(move |_, painter| {
            *lock(&slot) = Some(drawing.paint(painter));
        })),
    });
    ui.ctx().request_repaint();
    result
}

/// # Safety
/// `gl` has to be current, with a framebuffer of at least this size.
unsafe fn read_pixels(gl: &glow::Context, [width, height]: [u32; 2]) -> Vec<u8> {
    let mut pixels = vec![0; width as usize * height as usize * 4];
    // SAFETY: the caller made the context current, and `pixels` has room for all of them.
    unsafe {
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        gl.read_pixels(
            0,
            0,
            width as i32,
            height as i32,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut pixels)),
        );
    }
    pixels
}
