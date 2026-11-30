//! Minecraft skin drawing: the face on the account chip and a 3D model you can turn with the mouse.
//!
//! The model is drawn straight onto the Skia canvas: every box face becomes a parallelogram under an
//! orthographic camera, so an affine transform maps the skin's texture rectangle onto it. Boxes are
//! drawn back to front, faces turned away are skipped, and each face is shaded by its direction.
//! Nothing animates on its own; the model only moves while it is dragged.

use std::sync::Arc;

use freya::{
    engine::prelude::{
        AlphaType, BlendMode, Canvas, ColorType, FilterMode, ImageInfo, Matrix, MipmapMode, Paint, Rect as SkRect,
        SamplingOptions, SkData, SkImage, TileMode, color_filters, images,
    },
    prelude::*,
};

use crate::palette::Palette;

/// A skin decoded to 64×64 RGBA (old 64×32 skins get their left arm and leg from the right ones)
#[derive(Debug, Clone, PartialEq)]
pub struct SkinPixels {
    pub rgba: Arc<Vec<u8>>,
    pub slim: bool,
}

impl SkinPixels {
    pub fn decode(png: &[u8], slim: bool) -> Option<Self> {
        let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        if w != 64 || !(h == 64 || h == 32) {
            return None;
        }
        let mut rgba = vec![0u8; 64 * 64 * 4];
        rgba[..img.as_raw().len()].copy_from_slice(img.as_raw());
        if h == 32 {
            // legacy layout: copy right leg (0,16) → left leg (16,48), right arm (40,16) → left arm (32,48)
            let copy = |rgba: &mut Vec<u8>, (sx, sy): (usize, usize), (dx, dy): (usize, usize)| {
                for y in 0..16 {
                    for x in 0..16 {
                        let s = ((sy + y) * 64 + sx + x) * 4;
                        let d = ((dy + y) * 64 + dx + x) * 4;
                        let px: [u8; 4] = rgba[s..s + 4].try_into().unwrap_or([0; 4]);
                        rgba[d..d + 4].copy_from_slice(&px);
                    }
                }
            };
            copy(&mut rgba, (0, 16), (16, 48));
            copy(&mut rgba, (40, 16), (32, 48));
            // old skins often fill the hat layer with solid colour; like the game, a hat area
            // with no transparent pixel at all is treated as no hat
            let opaque = (0..16).all(|y| (32..64).all(|x| rgba[(y * 64 + x) * 4 + 3] == 255));
            if opaque {
                for y in 0..16 {
                    for x in 32..64 {
                        rgba[(y * 64 + x) * 4 + 3] = 0;
                    }
                }
            }
        }
        Some(Self { rgba: Arc::new(rgba), slim })
    }

    fn image(&self) -> Option<SkImage> {
        let info = ImageInfo::new((64, 64), ColorType::RGBA8888, AlphaType::Unpremul, None);
        images::raster_from_data(&info, SkData::new_copy(&self.rgba), 64 * 4)
    }
}

fn nearest() -> SamplingOptions {
    SamplingOptions::new(FilterMode::Nearest, MipmapMode::None)
}

/// Paint that samples the skin in texture coordinates, darkened by `light` (0–1)
fn skin_paint(image: &SkImage, light: f32) -> Option<Paint> {
    let shader = image.to_shader((TileMode::Clamp, TileMode::Clamp), nearest(), None)?;
    let mut paint = Paint::default();
    paint.set_anti_alias(false);
    paint.set_shader(shader);
    if light < 0.999 {
        let v = (light.clamp(0., 1.) * 255.).round() as u8;
        paint.set_color_filter(color_filters::blend(freya::engine::prelude::Color::from_rgb(v, v, v), BlendMode::Modulate));
    }
    Some(paint)
}

/// Draws texture rect (u, v, w, h) into the parallelogram a → b (along u) and a → c (along v)
fn draw_quad(canvas: &Canvas, paint: &Paint, tex: [f32; 4], a: (f32, f32), b: (f32, f32), c: (f32, f32)) {
    let [u0, v0, tw, th] = tex;
    let sx = (b.0 - a.0) / tw;
    let ky = (b.1 - a.1) / tw;
    let kx = (c.0 - a.0) / th;
    let sy = (c.1 - a.1) / th;
    let matrix = Matrix::new_all(sx, kx, a.0 - sx * u0 - kx * v0, ky, sy, a.1 - ky * u0 - sy * v0, 0., 0., 1.);
    canvas.save();
    canvas.concat(&matrix);
    canvas.draw_rect(SkRect::from_xywh(u0, v0, tw, th), paint);
    canvas.restore();
}

/// The face (and hat layer) at `size` logical pixels
pub fn face(p: Palette, skin: Option<SkinPixels>, size: f32) -> impl IntoElement {
    let base = rect().width(Size::px(size)).height(Size::px(size)).corner_radius((size * 0.22).max(3.));
    match skin {
        None => base.background(p.key_soft),
        Some(skin) => base.background(RenderCallback::new(move |ctx: &mut FillRenderContext| {
            let RenderTarget::Background { canvas, .. } = &ctx.target else { return };
            let Some(image) = skin.image() else { return };
            let s = ctx.size.width.min(ctx.size.height);
            let Some(paint) = skin_paint(&image, 1.) else { return };
            // face (8,8) then hat (40,8), slightly larger like in game
            draw_quad(canvas, &paint, [8., 8., 8., 8.], (0., 0.), (s, 0.), (0., s));
            draw_quad(canvas, &paint, [40., 8., 8., 8.], (0., 0.), (s, 0.), (0., s));
        })),
    }
}

// ---------- 3D model ----------

type V3 = [f32; 3];

/// One box of the model: geometry in model pixels, texture origin, outer layer inflation
struct Cuboid {
    min: V3,
    size: V3,
    uv: (f32, f32),
    inflate: f32,
}

struct Face {
    origin: V3,
    along_u: V3,
    along_v: V3,
    normal: V3,
    tex: [f32; 4],
}

impl Cuboid {
    fn faces(&self) -> [Face; 6] {
        let [w, h, d] = self.size;
        let (u, v) = self.uv;
        let g = self.inflate;
        let [x0, y0, z0] = [self.min[0] - g, self.min[1] - g, self.min[2] - g];
        let [x1, y1, z1] = [self.min[0] + w + g, self.min[1] + h + g, self.min[2] + d + g];
        let (gw, gh, gd) = (x1 - x0, y1 - y0, z1 - z0);
        [
            // front (+z)
            Face { origin: [x0, y1, z1], along_u: [gw, 0., 0.], along_v: [0., -gh, 0.], normal: [0., 0., 1.], tex: [u + d, v + d, w, h] },
            // back (-z)
            Face { origin: [x1, y1, z0], along_u: [-gw, 0., 0.], along_v: [0., -gh, 0.], normal: [0., 0., -1.], tex: [u + 2. * d + w, v + d, w, h] },
            // the player's right (-x)
            Face { origin: [x0, y1, z0], along_u: [0., 0., gd], along_v: [0., -gh, 0.], normal: [-1., 0., 0.], tex: [u, v + d, d, h] },
            // the player's left (+x)
            Face { origin: [x1, y1, z1], along_u: [0., 0., -gd], along_v: [0., -gh, 0.], normal: [1., 0., 0.], tex: [u + d + w, v + d, d, h] },
            // top
            Face { origin: [x0, y1, z0], along_u: [gw, 0., 0.], along_v: [0., 0., gd], normal: [0., 1., 0.], tex: [u + d, v, w, d] },
            // bottom
            Face { origin: [x0, y0, z1], along_u: [gw, 0., 0.], along_v: [0., 0., -gd], normal: [0., -1., 0.], tex: [u + d + w, v, w, d] },
        ]
    }

    fn center(&self) -> V3 {
        [self.min[0] + self.size[0] / 2., self.min[1] + self.size[1] / 2., self.min[2] + self.size[2] / 2.]
    }
}

/// Body parts as (inner box, outer layer box). The model faces +z; its right side is -x.
fn parts(slim: bool) -> Vec<(Cuboid, Cuboid)> {
    let arm = if slim { 3. } else { 4. };
    let part = |min: V3, size: V3, inner: (f32, f32), outer: (f32, f32), g: f32| {
        (Cuboid { min, size, uv: inner, inflate: 0. }, Cuboid { min, size, uv: outer, inflate: g })
    };
    vec![
        part([-4., 24., -4.], [8., 8., 8.], (0., 0.), (32., 0.), 0.5),
        part([-4., 12., -2.], [8., 12., 4.], (16., 16.), (16., 32.), 0.25),
        part([-4. - arm, 12., -2.], [arm, 12., 4.], (40., 16.), (40., 32.), 0.25),
        part([4., 12., -2.], [arm, 12., 4.], (32., 48.), (48., 48.), 0.25),
        part([-4., 0., -2.], [4., 12., 4.], (0., 16.), (0., 32.), 0.25),
        part([0., 0., -2.], [4., 12., 4.], (16., 48.), (0., 48.), 0.25),
    ]
}

/// Turn around y (yaw), then tilt around x (pitch). Model center is at y = 16.
fn rotate(p: V3, yaw: f32, pitch: f32) -> V3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let x = p[0] * cy + p[2] * sy;
    let z = -p[0] * sy + p[2] * cy;
    let y = p[1];
    [x, y * cp - z * sp, y * sp + z * cp]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Draws the whole model into a `width × height` area
fn draw_model(canvas: &Canvas, skin: &SkinPixels, width: f32, height: f32, yaw: f32, pitch: f32, outer: bool) {
    let Some(image) = skin.image() else { return };
    let scale = (height / 40.).min(width / 26.);
    let (cx, cy) = (width / 2., height / 2.);
    let project = |p: V3| {
        let r = rotate([p[0], p[1] - 16., p[2]], yaw, pitch);
        (cx + r[0] * scale, cy - r[1] * scale)
    };
    let light_dir = {
        let l: V3 = [-0.45, 0.65, 0.62];
        let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        [l[0] / n, l[1] / n, l[2] / n]
    };

    let mut order: Vec<(f32, (Cuboid, Cuboid))> = parts(skin.slim)
        .into_iter()
        .map(|part| {
            let c = part.0.center();
            (rotate([c[0], c[1] - 16., c[2]], yaw, pitch)[2], part)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));

    for (_, (inner, layer)) in &order {
        let boxes: &[&Cuboid] = if outer { &[inner, layer] } else { &[inner] };
        for cuboid in boxes {
            for face in cuboid.faces() {
                let n = rotate(face.normal, yaw, pitch);
                if n[2] <= 0.001 {
                    continue;
                }
                let lit = (n[0] * light_dir[0] + n[1] * light_dir[1] + n[2] * light_dir[2]).max(0.);
                let Some(paint) = skin_paint(&image, 0.58 + 0.42 * lit) else { continue };
                let a = project(face.origin);
                let b = project(add(face.origin, face.along_u));
                let c = project(add(face.origin, face.along_v));
                draw_quad(canvas, &paint, face.tex, a, b, c);
            }
        }
    }
}

/// The 3D model; drag to turn it. `yaw`/`pitch` are kept by the caller so buttons can set them.
#[derive(PartialEq)]
pub struct SkinViewer {
    pub p: Palette,
    pub skin: Option<SkinPixels>,
    pub yaw: State<f32>,
    pub pitch: State<f32>,
    pub outer: bool,
    pub height: f32,
    /// A PNG dropped on the model
    pub on_drop: EventHandler<std::path::PathBuf>,
}

impl Component for SkinViewer {
    fn render(&self) -> impl IntoElement {
        let mut yaw = self.yaw;
        let mut pitch = self.pitch;
        let mut drag = use_state(|| None::<(f64, f64, f32, f32)>);
        let skin = self.skin.clone();
        let (y, pt, outer) = (*yaw.read(), *pitch.read(), self.outer);
        let on_drop = self.on_drop.clone();
        let stage = rect()
            .width(Size::fill())
            .height(Size::px(self.height))
            .corner_radius(18.)
            .on_mouse_down(move |e: Event<MouseEventData>| {
                let at = e.global_location;
                drag.set(Some((at.x, at.y, *yaw.read(), *pitch.read())));
            })
            .on_global_pointer_move(move |e: Event<PointerEventData>| {
                let Some((x0, y0, yaw0, pitch0)) = *drag.read() else { return };
                let at = e.global_location();
                yaw.set(yaw0 + ((at.x - x0) as f32) * 0.012);
                pitch.set((pitch0 + ((at.y - y0) as f32) * 0.008).clamp(-1.2, 1.2));
            })
            .on_global_pointer_up(move |_| drag.set(None))
            .on_file_drop(move |e: Event<FileEventData>| {
                if let Some(path) = e.file_paths.first() {
                    on_drop.call(path.clone());
                }
            });
        match skin {
            Some(skin) => stage.background(RenderCallback::new(move |ctx: &mut FillRenderContext| {
                let RenderTarget::Background { canvas, .. } = &ctx.target else { return };
                draw_model(canvas, &skin, ctx.size.width, ctx.size.height, y, pt, outer);
            })),
            None => stage
                .background(self.p.surface_2)
                .main_align(Alignment::Center)
                .cross_align(Alignment::Center)
                .child(label().text("스킨이 없어요").color(self.p.muted)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_seen_from_the_front_are_front_top_and_one_side() {
        let head = &parts(false)[0].0;
        let seen: Vec<usize> = head
            .faces()
            .iter()
            .enumerate()
            .filter(|(_, f)| rotate(f.normal, 0.4, 0.3)[2] > 0.001)
            .map(|(i, _)| i)
            .collect();
        // front, the player's right (turned towards us), top
        assert_eq!(seen, vec![0, 2, 4]);
    }

    #[test]
    fn slim_arms_are_thinner() {
        assert_eq!(parts(true)[2].0.size[0], 3.);
        assert_eq!(parts(false)[2].0.size[0], 4.);
        // the right arm touches the body on the right side
        assert_eq!(parts(true)[2].0.min[0] + 3., -4.);
    }

    #[test]
    fn legacy_skins_get_left_limbs() {
        // a 64×32 PNG with one red pixel on the right leg's front
        let mut img = image::RgbaImage::new(64, 32);
        img.put_pixel(4, 20, image::Rgba([255, 0, 0, 255]));
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let skin = SkinPixels::decode(&png, false).unwrap();
        let at = |x: usize, y: usize| skin.rgba[(y * 64 + x) * 4];
        assert_eq!(at(4, 20), 255);
        assert_eq!(at(20, 52), 255);
    }
}

#[cfg(test)]
mod preview {
    use freya::engine::prelude::{EncodedImageFormat, raster_n32_premul};

    use super::*;

    /// Draws the model and face to a PNG for a look:
    /// `SKIN_PNG=<skin.png> SKIN_OUT=<out.png> cargo test -p dl-app skin::preview -- --ignored`
    #[test]
    #[ignore]
    fn render_to_file() {
        let (Ok(input), Ok(out)) = (std::env::var("SKIN_PNG"), std::env::var("SKIN_OUT")) else { return };
        let slim = std::env::var("SKIN_SLIM").is_ok();
        let skin = if input == "debug" {
            // every face its own colour: front green, back red, right blue, left yellow, top white, bottom magenta
            let mut rgba = vec![0u8; 64 * 64 * 4];
            let mut fill = |x0: usize, y0: usize, w: usize, h: usize, c: [u8; 4]| {
                for y in y0..y0 + h {
                    for x in x0..x0 + w {
                        rgba[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4].copy_from_slice(&c);
                    }
                }
            };
            for (u, v, w, h, d) in [(0, 0, 8, 8, 8), (16, 16, 8, 12, 4), (40, 16, 4, 12, 4), (32, 48, 4, 12, 4), (0, 16, 4, 12, 4), (16, 48, 4, 12, 4)] {
                fill(u + d, v + d, w, h, [40, 200, 60, 255]);
                fill(u + 2 * d + w, v + d, w, h, [220, 40, 40, 255]);
                fill(u, v + d, d, h, [40, 90, 230, 255]);
                fill(u + d + w, v + d, d, h, [240, 220, 40, 255]);
                fill(u + d, v, w, d, [250, 250, 250, 255]);
                fill(u + d + w, v, w, d, [220, 40, 220, 255]);
            }
            // eyes on the face's upper half, mouth lower: shows which way is up
            fill(9, 11, 2, 2, [0, 0, 0, 255]);
            fill(13, 11, 2, 2, [0, 0, 0, 255]);
            fill(10, 14, 4, 1, [0, 0, 0, 255]);
            SkinPixels { rgba: Arc::new(rgba), slim }
        } else {
            SkinPixels::decode(&std::fs::read(input).unwrap(), slim).unwrap()
        };
        let mut surface = raster_n32_premul((900, 440)).unwrap();
        let canvas = surface.canvas();
        canvas.clear(freya::engine::prelude::Color::from_rgb(40, 44, 40));
        for (i, (yaw, pitch)) in [(-0.55, 0.22), (-std::f32::consts::FRAC_PI_2, 0.0), (std::f32::consts::PI - 0.55, 0.22), (0.9, -0.5)].iter().enumerate() {
            canvas.save();
            canvas.translate((i as f32 * 200., 0.));
            draw_model(canvas, &skin, 200., 400., *yaw, *pitch, true);
            canvas.restore();
        }
        let image = skin.image().unwrap();
        let paint = skin_paint(&image, 1.).unwrap();
        canvas.save();
        canvas.translate((820., 360.));
        draw_quad(canvas, &paint, [8., 8., 8., 8.], (0., 0.), (64., 0.), (0., 64.));
        draw_quad(canvas, &paint, [40., 8., 8., 8.], (0., 0.), (64., 0.), (0., 64.));
        canvas.restore();
        let data = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap();
        std::fs::write(out, data.as_bytes()).unwrap();
    }
}
