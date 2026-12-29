use vello::Scene;
use vello::peniko::ImageData;
use vello::wgpu::util::{BufferInitDescriptor, DeviceExt};
use vello::wgpu::{
    AddressMode, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, BlendState, BufferBindingType,
    BufferUsages, ColorTargetState, ColorWrites, CommandEncoder, Device, Extent3d, FilterMode,
    FragmentState, LoadOp, MipmapFilterMode, Operations, Origin3d, PipelineLayoutDescriptor,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    Sampler, SamplerBindingType, SamplerDescriptor, ShaderModule, ShaderStages, StoreOp,
    TexelCopyTextureInfo, Texture, TextureAspect, TextureDescriptor, TextureDimension,
    TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
    TextureViewDimension, VertexState, include_wgsl,
};

use crate::Glass;
use crate::graphics::{Area, Color, Corners, Transform};
use crate::style::PRESET_STRENGTH;

use super::paint::device_area;
use super::{Gpu, shape, texture};

/*
 * hyprland-shell patch: liquid glass, after rust-glass
 * (https://github.com/MasterKPG/rust-glass, MIT, see LICENSE-rust-glass)
 *
 * the canvas under the glass is copied, blurred into smaller levels, and read
 * back bent through the lens by glass.wgsl, which writes the finished pixels
 */

// the copy and up to five blurred levels, each half the size of the one before
const LEVELS: u32 = 6;

// backdrop copies kept for the next frame, enough for a bar's sections and a few controls
const KEEP: usize = 8;

pub(super) struct Pipes {
    // writes the finished pixels over the copied region
    replace: RenderPipeline,

    // lays the glass over the canvas, for glass with nothing behind it
    over: RenderPipeline,

    downsample: RenderPipeline,

    inputs: BindGroupLayout,
    level_inputs: BindGroupLayout,
    sampler: Sampler,

    // stands in for the copy when nothing is behind the glass
    nothing: Texture,

    spare: Vec<Texture>,
}

impl Pipes {
    fn new(device: &Device) -> Self {
        let module = device.create_shader_module(include_wgsl!("glass.wgsl"));

        let inputs = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("glass"),
            entries: &[uniform_entry(), backdrop_entry(), sampler_entry()],
        });

        let level_inputs = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("glass levels"),
            entries: &[backdrop_entry(), sampler_entry()],
        });

        let over = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);

        let replace = pipeline(device, &module, &inputs, "vertex", "fragment", None);
        let over = pipeline(device, &module, &inputs, "vertex", "fragment", over);
        let downsample = pipeline(device, &module, &level_inputs, "whole", "downsample", None);

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("glass"),
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            address_mode_w: AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });

        let nothing = backdrop(device, 1, 1, 1);

        Self {
            replace,
            over,
            downsample,
            inputs,
            level_inputs,
            sampler,
            nothing,
            spare: Vec::new(),
        }
    }

    fn take(&mut self, device: &Device, width: u32, height: u32, levels: u32) -> Texture {
        let fits = |texture: &Texture| {
            texture.width() == width
                && texture.height() == height
                && texture.mip_level_count() == levels
        };

        match self.spare.iter().position(fits) {
            Some(index) => self.spare.swap_remove(index),
            None => backdrop(device, width, height, levels),
        }
    }

    fn give_back(&mut self, texture: Texture) {
        if self.spare.len() >= KEEP {
            self.spare.remove(0);
        }

        self.spare.push(texture);
    }

    // each level drawn from the one before it
    fn blur_levels(&self, device: &Device, encoder: &mut CommandEncoder, texture: &Texture) {
        for level in 1..texture.mip_level_count() {
            let source = level_view(texture, level - 1);
            let target = level_view(texture, level);

            let inputs = device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.level_inputs,
                entries: &[
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(&source),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                ],
            });

            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });

            pass.set_pipeline(&self.downsample);
            pass.set_bind_group(0, &inputs, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

// the numbers that make a preset into the look it has at a strength, in logical pixels
struct Look {
    refraction: f32,
    depth: f32,
    outer_refraction: f32,
    outer_depth: f32,
    blur: f32,

    // the face as a veil over what is behind: lo + c (hi - lo) is c faded towards gray
    gray: f32,
    veil: f32,
}

impl Look {
    fn new(glass: &Glass, smallest_half: f32, opacity: f32) -> Self {
        // from clear over the preset to frosted
        let setting = glass.strength;
        let frost = ((setting - PRESET_STRENGTH) / (1.0 - PRESET_STRENGTH)).max(0.0);
        let clear = ((PRESET_STRENGTH - setting) / PRESET_STRENGTH).max(0.0);
        let frost = frost * glass.tint_response;
        let clear = clear * glass.tint_response;

        // the curved part can't be wider than the glass, and the bend scales with it
        let fit = (smallest_half * 0.98 / glass.depth.max(0.1)).min(1.0);

        let d = glass.darkness;

        let mut lo = lerp(glass.light_range.0, glass.dark_range.0, d);
        let mut hi = lerp(glass.light_range.1, glass.dark_range.1, d);

        if glass.tint.a == 0 {
            lo *= 1.0 - 0.05 * clear;
            hi = lerp(hi, 1.0, 0.25 * clear);
        }

        let solid = frost * 0.72;

        // frosted dark glass goes near black, darker than rust-glass's 0.13 to 0.18
        lo = lerp(lo, lerp(0.97, 0.06, d), solid);
        hi = lerp(hi, lerp(1.0, 0.10, d), solid);

        let mut veil = (1.0 - (hi - lo)).clamp(0.0, 1.0);

        let gray = if veil > 0.001 {
            (lo / veil).clamp(0.0, 1.0)
        } else {
            0.0
        };

        // clearer than the preset thins the veil too, so the setting reaches see-through
        // glass; dark glass keeps more of its tint, so it stays dark on a bright backdrop
        veil *= 1.0 - lerp(0.7, 0.35, d) * clear;

        Self {
            refraction: glass.refraction * fit.max(0.35) * opacity,
            depth: glass.depth * fit,
            outer_refraction: glass.outer_refraction * fit * opacity,
            outer_depth: glass.outer_depth * fit,
            blur: glass.blur * (1.0 + frost * 1.5) * (1.0 - 0.62 * clear),
            gray,
            veil,
        }
    }
}

impl Gpu {
    /*
     * glass over what the canvas holds inside the region; a turned or skewed
     * glass gets the plain blur and the veil instead, handing back the copy vello
     * then reads from
     */
    #[allow(clippy::too_many_arguments)]
    pub(super) fn glass(
        &mut self,
        canvas: &Texture,
        scene: &mut Scene,
        area: Area,
        radius: Corners,
        transform: Transform,
        glass: &Glass,
        opacity: f32,
    ) -> Option<ImageData> {
        let opacity = opacity.clamp(0.0, 1.0);

        let [top, right, bottom, left] = glass.bleed;

        let shape = Area::new(
            area.x - left,
            area.y - top,
            area.width + left + right,
            area.height + top + bottom,
        );

        let Some(scale) = transform.even_scale() else {
            return self.frosted(canvas, scene, area, radius, transform, glass, opacity);
        };

        let shape = device_area(shape, transform);

        if shape.width < 1.0 || shape.height < 1.0 {
            return None;
        }

        let look = Look::new(glass, shape.width.min(shape.height) * 0.5 / scale, opacity);

        // room for the shadow around the glass, or a pixel for the smooth edge
        let pad = if glass.shadow > 0.0 {
            (glass.shadow_radius * 2.0 + glass.shadow_y.abs() + 3.0) * scale
        } else {
            1.0
        };

        let canvas_width = canvas.width() as f32;
        let canvas_height = canvas.height() as f32;

        let x0 = (shape.x - pad).floor().max(0.0);
        let y0 = (shape.y - pad).floor().max(0.0);
        let x1 = (shape.x + shape.width + pad).ceil().min(canvas_width);
        let y1 = (shape.y + shape.height + pad).ceil().min(canvas_height);

        if x1 <= x0 || y1 <= y0 {
            return None;
        }

        let width = (x1 - x0) as u32;
        let height = (y1 - y0) as u32;

        let mut pipes = match self.glass_pipes.take() {
            Some(pipes) => pipes,
            None => Pipes::new(&self.device),
        };

        let mut encoder = self.take_encoder();

        // the copy, and blurred levels when the glass blurs
        let copied = glass.backdrop.then(|| {
            let levels = if look.blur > 0.0 || glass.light_spill > 0.0 {
                levels_for(width, height)
            } else {
                1
            };

            let copy = pipes.take(&self.device, width, height, levels);

            let area = TexelCopyTextureInfo {
                texture: canvas,
                mip_level: 0,
                origin: Origin3d {
                    x: x0 as u32,
                    y: y0 as u32,
                    z: 0,
                },
                aspect: TextureAspect::All,
            };

            let size = Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };

            encoder.copy_texture_to_texture(area, copy.as_image_copy(), size);

            pipes.blur_levels(&self.device, &mut encoder, &copy);

            copy
        });

        let (backdrop, copy_area) = match &copied {
            Some(copy) => (copy, [x0, y0, width as f32, height as f32]),
            None => (&pipes.nothing, [x0, y0, 1.0, 1.0]),
        };

        let levels = backdrop.mip_level_count();

        let radius = radius.map(|corner| corner * scale).to_array();
        let corners = radius.map(|corner| squircle(corner, shape.width, shape.height));

        let d = glass.darkness;
        let s = scale;

        // where the light comes from, clockwise from straight above
        let light = [glass.light.sin(), -glass.light.cos()];

        let tint = [
            f32::from(glass.tint.r) / 255.0,
            f32::from(glass.tint.g) / 255.0,
            f32::from(glass.tint.b) / 255.0,
            f32::from(glass.tint.a) / 255.0,
        ];

        let rows = [
            [x0, y0, x1, y1],
            copy_area,
            [canvas_width, canvas_height, s, (levels - 1) as f32],
            [
                shape.x + shape.width * 0.5,
                shape.y + shape.height * 0.5,
                shape.width * 0.5,
                shape.height * 0.5,
            ],
            corners.map(|corner| corner.0),
            corners.map(|corner| corner.1),
            corners.map(|corner| corner.2),
            [
                look.refraction * s,
                look.depth * s,
                look.outer_refraction * s,
                look.outer_depth * s,
            ],
            [
                glass.dispersion,
                look.blur * s * opacity.sqrt(),
                glass.saturation,
                opacity,
            ],
            [
                look.gray,
                look.veil,
                d,
                if copied.is_some() { 1.0 } else { 0.0 },
            ],
            [
                (glass.rim * lerp(1.0, 0.72, d)).min(1.0),
                glass.rim_width * s.max(1.0),
                glass.rim_base,
                glass.dark_edge.min(0.9),
            ],
            [
                glass.light_spill * opacity,
                glass.inner_glow * lerp(1.0, 0.6, d),
                glass.inner_shadow,
                glass.brightness,
            ],
            [
                glass.shadow.min(0.6) * opacity,
                glass.shadow_radius * s,
                glass.shadow_y * s,
                glass.shadow_tint,
            ],
            tint,
            [light[0], light[1], 1.0, 0.0],
        ];

        let values = self.glass_uniform(&rows);

        let backdrop_view = texture::view(backdrop);

        let inputs = self.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipes.inputs,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: values.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(&backdrop_view),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::Sampler(&pipes.sampler),
                },
            ],
        });

        let target = texture::view(canvas);

        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });

            let pipeline = if copied.is_some() {
                &pipes.replace
            } else {
                &pipes.over
            };

            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &inputs, &[]);
            pass.draw(0..6, 0..1);
        }

        self.keep_encoder(encoder);

        if let Some(copy) = copied {
            pipes.give_back(copy);
        }

        self.glass_pipes = Some(pipes);

        None
    }

    // a turned glass: blurred, under the veil, without the lens
    #[allow(clippy::too_many_arguments)]
    fn frosted(
        &mut self,
        canvas: &Texture,
        scene: &mut Scene,
        area: Area,
        radius: Corners,
        transform: Transform,
        glass: &Glass,
        opacity: f32,
    ) -> Option<ImageData> {
        let path = area.trace(radius)?;

        let look = Look::new(glass, area.width.min(area.height) * 0.5, opacity);

        let blurred = if glass.backdrop && look.blur > 0.0 {
            self.blur(canvas, scene, &path, transform, look.blur)
        } else {
            None
        };

        let gray = (look.gray * 255.0).round() as u8;
        let veil = (look.veil * opacity * 255.0).round() as u8;

        shape::fill(scene, &path, transform, Color::rgba(gray, gray, gray, veil));

        if glass.tint.a > 0 {
            let alpha = (f32::from(glass.tint.a) * opacity).round() as u8;
            let tint = Color::rgba(glass.tint.r, glass.tint.g, glass.tint.b, alpha);

            shape::fill(scene, &path, transform, tint);
        }

        blurred
    }

    fn glass_uniform(&self, rows: &[[f32; 4]]) -> vello::wgpu::Buffer {
        let bytes: Vec<u8> = rows
            .iter()
            .flatten()
            .flat_map(|value| value.to_ne_bytes())
            .collect();

        self.device.create_buffer_init(&BufferInitDescriptor {
            label: Some("glass"),
            contents: &bytes,
            usage: BufferUsages::UNIFORM,
        })
    }
}

/*
 * a corner of this radius as rust-glass draws it: a superellipse reaching
 * 1.35 times as far that touches the circle on the diagonal, and a capsule's
 * ends squared off a little; width, height and the curve's exponent
 */
fn squircle(radius: f32, width: f32, height: f32) -> (f32, f32, f32) {
    let half = width.min(height) * 0.5;

    if radius >= half - 0.01 {
        let long = width.max(height);
        let short = width.min(height).max(0.1);
        let k = ((long / short) - 1.0).clamp(0.0, 0.3) / 0.3;

        let rx = (half * 1.16).min(width * 0.5);
        let ry = (half * 1.16).min(height * 0.5);

        return (lerp(half, rx, k), lerp(half, ry, k), lerp(2.0, 2.18, k));
    }

    let radius = radius.max(0.0);
    let want = radius * 1.35;
    let room = (half - radius).max(0.0) / (want - radius).max(0.01);
    let k = room.clamp(0.0, 1.0);
    let r = lerp(radius.min(half), want, k).max(0.01);

    (r, r, lerp(2.0, 2.83, k))
}

fn levels_for(width: u32, height: u32) -> u32 {
    let smallest = width.min(height).max(1);

    (u32::BITS - smallest.leading_zeros()).min(LEVELS)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn backdrop(device: &Device, width: u32, height: u32, levels: u32) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some("glass backdrop"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT
            | TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn level_view(texture: &Texture, level: u32) -> TextureView {
    texture.create_view(&TextureViewDescriptor {
        base_mip_level: level,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

fn pipeline(
    device: &Device,
    module: &ShaderModule,
    inputs: &BindGroupLayout,
    vertex: &str,
    fragment: &str,
    blend: Option<BlendState>,
) -> RenderPipeline {
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(inputs)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some("glass"),
        layout: Some(&layout),
        vertex: VertexState {
            module,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(FragmentState {
            module,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(ColorTargetState {
                format: TextureFormat::Rgba8Unorm,
                blend,
                write_mask: ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn uniform_entry() -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: 0,
        visibility: ShaderStages::VERTEX_FRAGMENT,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn backdrop_entry() -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: 1,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry() -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: 2,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Sampler(SamplerBindingType::Filtering),
        count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_is_valid_wgsl() {
        use vello::wgpu::naga;

        let module = naga::front::wgsl::parse_str(include_str!("glass.wgsl"))
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(include_str!("glass.wgsl"))));

        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        );

        validator.validate(&module).expect("glass.wgsl validates");
    }

    #[test]
    fn corners_touch_the_circle_and_capsules_stay_round() {
        // a small radius on a big rectangle gets the full continuous curve
        let (rx, ry, power) = squircle(10.0, 200.0, 100.0);
        assert_eq!((rx, ry), (13.5, 13.5));
        assert!((power - 2.83).abs() < 0.001);

        // a square capsule is a circle
        let (rx, ry, power) = squircle(50.0, 100.0, 100.0);
        assert_eq!((rx, ry, power), (50.0, 50.0, 2.0));

        // a long capsule squares its ends off a little, never past the rectangle
        let (rx, ry, power) = squircle(f32::MAX, 300.0, 40.0);
        assert!(rx > 20.0 && ry <= 20.0);
        assert!((power - 2.18).abs() < 0.001);
    }

    #[test]
    fn blurred_levels_stop_at_a_pixel() {
        assert_eq!(levels_for(1, 1), 1);
        assert_eq!(levels_for(8, 100), 4);
        assert_eq!(levels_for(1920, 40), LEVELS);
    }

    #[test]
    fn the_preset_veils_light_glass_white_and_dark_glass_gray() {
        let light = Look::new(&Glass::regular(), 100.0, 1.0);
        assert!((light.gray - 1.0).abs() < 0.01);
        assert!((light.veil - 0.62).abs() < 0.01);

        let dark = Look::new(&Glass::regular().dark(true), 100.0, 1.0);
        assert!((dark.gray - 0.03).abs() < 0.01);
        assert!((dark.veil - 0.66).abs() < 0.01);

        // clear dark glass keeps more of its veil than clear light glass
        let clear_light = Look::new(&Glass::regular().strength(0.0), 100.0, 1.0);
        let clear_dark = Look::new(&Glass::regular().dark(true).strength(0.0), 100.0, 1.0);
        assert!(clear_dark.veil / dark.veil > clear_light.veil / light.veil);
        assert!(clear_dark.gray < 0.05);

        // clear glass is thinner, frosted glass thicker
        let clear = Look::new(&Glass::regular().strength(0.0), 100.0, 1.0);
        let frosted = Look::new(&Glass::regular().strength(1.0), 100.0, 1.0);
        assert!(clear.veil < light.veil && light.veil < frosted.veil);
    }
}
