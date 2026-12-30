use crate::scene::{self, Scene};
use std::sync::atomic::{AtomicBool, Ordering};
use wgpu::*;
static ADAPTERS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
pub fn adapters() -> &'static [String] {
    ADAPTERS.get().map_or(&[], Vec::as_slice)
}
fn adapter_name(adapter: &Adapter) -> String {
    let info = adapter.get_info();
    format!("{} ({:?})", info.name, info.backend)
}
#[derive(Clone, Copy, PartialEq)]
enum Output {
    Standard,
    Png16,
    Hdr,
    Original,
}
impl Output {
    fn format(self) -> TextureFormat {
        match self {
            Self::Standard | Self::Original => TextureFormat::Rgba8Unorm,
            Self::Png16 => TextureFormat::Rgba16Uint,
            Self::Hdr => TextureFormat::Rgba16Float,
        }
    }
    fn bytes(self) -> u32 {
        if matches!(self, Self::Standard | Self::Original) {
            4
        } else {
            8
        }
    }
}
struct RouteKey {
    values: Vec<[f32; 4]>,
    profile: std::sync::Arc<crate::structure::Profile>,
    filaments: u32,
    fixed: bool,
    preview_repository: Option<usize>,
    live: crate::live::Live,
}
#[derive(Clone, Copy)]
struct Pass {
    phase: f64,
    lens: [f32; 2],
    pixel: [f32; 2],
    weight: f32,
    output: Output,
}
impl Pass {
    fn new(s: &Scene, v: &crate::visual::Visual, frame: u32, i: u32, output: Output) -> Self {
        let samples = v.samples();
        let spatial = v.spatial_samples();
        let temporal = samples / spatial;
        let delta = ((i / spatial) as f64 + 0.5) / temporal as f64 - 0.5;
        let phase = s.phase_fraction(frame as f64 + delta * v.shutter as f64 / 360.);
        let x = i % spatial;
        let jitter = |j: u32| (j as f32 + 0.5) / spatial as f32 - 0.5;
        let angle = i as f32 * 2.3999631;
        let r = ((i as f32 + 0.5) / samples as f32).sqrt();
        Self {
            phase,
            lens: if samples == 1 {
                [0.; 2]
            } else {
                [r * angle.cos(), r * angle.sin()]
            },
            pixel: [
                jitter(x),
                jitter((x * [0, 1, 1, 2, 3, 2, 5, 3, 3][spatial as usize]) % spatial),
            ],
            weight: 1. / samples as f32,
            output,
        }
    }
}
struct Shading {
    compute: ComputePipeline,
    lines: RenderPipeline,
    down: RenderPipeline,
    combine: RenderPipeline,
}
struct Bindings {
    compute_bg: BindGroup,
    lines_bg: BindGroup,
}
struct Geometry {
    vertices: Buffer,
    capacity: u32,
    original: Bindings,
    cinema: Bindings,
}
pub(crate) fn vertex_capacity(points: u32) -> u32 {
    points.next_power_of_two().min(4_000_000)
}
struct Prepared {
    layout: Scene,
    params: [[f32; 4]; 29],
    spine: Vec<scene::Sample>,
}
impl Prepared {
    fn set_effects(&mut self, centre: &Scene, frame: u32, mid: f64) {
        // Only the final pass composites the post effects. Sample them at
        // frame centre regardless of the final shutter sample's animation.
        let params = &mut self.params;
        let fx = &centre.finish.fx;
        if fx.active() {
            params[24].copy_from_slice(&fx.levels[..4]);
            params[25][..3].copy_from_slice(&fx.levels[4..7]);
            params[26].copy_from_slice(&fx.levels[7..11]);
            params[27].copy_from_slice(&fx.levels[11..]);
            params[28][0] = mid as f32;
            params[25][3] = fx.mix;
            // Use the output frame rather than warped source time, including for shutter samples.
            // Pack the index into normal f32 bits. A numeric cast aliases
            // consecutive frames beyond 2^24 (1000 fps × 3600 s / 0.125).
            let index = frame % centre.count() / fx.grain_hold.max(1);
            params[14][3] = f32::from_bits(1_f32.to_bits() + index);
        }
    }
}
pub struct Renderer {
    geometry: Option<Geometry>,
    original: Shading,
    cinema: Shading,
    adapter: String,
    bounds: Buffer,
    high: RenderPipeline,
    png: RenderPipeline,
    device: Device,
    queue: Queue,
    params: Buffer,
    spine: Buffer,
    strands: Buffer,
    targets: Option<Targets>,
    routes: Option<RouteKey>,
    #[cfg(test)]
    reference_dispatch: bool,
    #[cfg(test)]
    dispatch_count: usize,
}
const ANCHOR_FLOATS: usize = crate::finish::MAX * 2 + 1;
// Streak taps reach 64 reference pixels in each direction at every budget.
fn gutter(s: &Scene) -> u32 {
    if !s.finish.fx.active() || s.finish.fx.levels[3] == 0. {
        return 256;
    }
    let reach = (64. * s.scale_px()).ceil() as u32;
    reach.next_multiple_of(64).max(256)
}

// Trade height for width when the horizontal kernel outgrows a square
// tile. At 32768 px and 192 MiB the largest gutter is 1152 px, leaving
// a 256 x 128 core in a 2560 x 640 tile (same area as 1280 x 1280).
pub(crate) fn tile_shape(s: &Scene, bpp: u32) -> (u32, u32) {
    let limit = s.visual.tile_limit();
    if s.width <= limit && s.height <= limit {
        return (s.width, s.height);
    }
    let width = limit.max(2 * gutter(s) + 256).min(s.width);
    let rows = if s.width > 16384 || bpp == 8 {
        1024
    } else {
        2048
    };
    let height = (limit * limit / width / 64 * 64).min(limit).min(rows + 512);
    (width, height.min(s.height))
}

/// Base settings only. Animated effects and shutter can change the cost per frame.
pub(crate) fn work_estimate(s: &Scene) -> String {
    if !(1..=32768).contains(&s.width)
        || !(1..=32768).contains(&s.height)
        || s.visual.validate().is_err()
    {
        return "Check output settings".into();
    }
    let (w, h) = tile_shape(s, 4);
    let across = if w == s.width {
        1
    } else {
        1 + (s.width - w).div_ceil(w - 2 * gutter(s))
    };
    let down = if h == s.height {
        1
    } else {
        s.height.div_ceil(h - 512)
    };
    let samples = s.visual.samples();
    format!(
        "Base RGBA8 · {} tiles × {samples} samples = {} strand passes per frame",
        across * down,
        across * down * samples
    )
}

// Slide edge tiles flush against the canvas. The hardware clamp sampler
// then sees exactly the same outermost strand pixels as a single pass.
fn tile_origin(start: u32, extent: u32, tile: u32, pad: u32) -> u32 {
    start.saturating_sub(pad).min(extent - tile)
}
// Keep anchor data at a fixed aligned offset before the variable-size colour
// transfer. Only the current intersection is mapped, even in a reused buffer.
const PIXEL_OFFSET: u64 = ((ANCHOR_FLOATS * 4) as u64).next_multiple_of(256);
fn transfer(w: u32, h: u32, output: Output) -> (u32, u64) {
    let stride = (w * output.bytes()).next_multiple_of(256);
    (stride, PIXEL_OFFSET + u64::from(stride) * u64::from(h))
}
struct Targets {
    anchors: [f32; ANCHOR_FLOATS],
    output: Output,
    images: Vec<TextureView>,
    out: Texture,
    read: Buffer,
    groups: Vec<BindGroup>,
}
fn group(d: &Device, l: BindGroupLayout, resources: &[(u32, BindingResource)]) -> BindGroup {
    d.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout: &l,
        entries: &resources
            .iter()
            .map(|(binding, resource)| BindGroupEntry {
                binding: *binding,
                resource: resource.clone(),
            })
            .collect::<Vec<_>>(),
    })
}
fn pipeline(
    d: &Device,
    m: &ShaderModule,
    vs: &str,
    fs: &str,
    format: TextureFormat,
    add: bool,
) -> RenderPipeline {
    let blend = BlendComponent {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::One,
        operation: BlendOperation::Add,
    };
    d.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(fs),
        layout: None,
        vertex: VertexState {
            module: m,
            entry_point: Some(vs),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(FragmentState {
            module: m,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(ColorTargetState {
                format,
                blend: add.then_some(BlendState {
                    color: blend,
                    alpha: blend,
                }),
                write_mask: ColorWrites::ALL,
            })],
        }),
        primitive: PrimitiveState {
            topology: PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
fn buffer(d: &Device, usage: BufferUsages, size: u64) -> Buffer {
    d.create_buffer(&BufferDescriptor {
        label: None,
        size,
        usage,
        mapped_at_creation: false,
    })
}
impl Renderer {
    #[cfg(test)]
    pub fn new() -> Result<Self, String> {
        Self::for_adapter("")
    }
    pub(crate) fn for_adapter(name: &str) -> Result<Self, String> {
        // Reuse backend discovery across the preview, gallery and export workers.
        // Each renderer still owns its device, queue, resources and adapter choice.
        static INSTANCE: std::sync::OnceLock<Instance> = std::sync::OnceLock::new();
        let instance = INSTANCE.get_or_init(Instance::default);
        let list = || pollster::block_on(instance.enumerate_adapters(Backends::all()));
        ADAPTERS.get_or_init(|| list().iter().map(adapter_name).collect());
        let adapter = if name.is_empty() {
            pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
                power_preference: PowerPreference::HighPerformance,
                ..Default::default()
            }))
            .map_err(|e| e.to_string())?
        } else {
            list()
                .into_iter()
                .find(|a| adapter_name(a) == name)
                .ok_or("Selected GPU is unavailable. Choose Automatic under GPU and memory.")?
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let d = &device;
        let module = |src: &'static str| {
            d.create_shader_module(ShaderModuleDescriptor {
                label: None,
                source: ShaderSource::Wgsl(src.into()),
            })
        };
        let weave = module(include_str!("weave.wgsl"));
        let light = module(concat!(
            include_str!("light.wgsl"),
            "\n",
            include_str!("bloom.wgsl")
        ));
        let high = pipeline(d, &light, "full", "combine", Output::Hdr.format(), false);
        let png = pipeline(d, &light, "full", "png16", Output::Png16.format(), false);
        let params = buffer(d, BufferUsages::UNIFORM | BufferUsages::COPY_DST, 29 * 16);
        let bounds = buffer(
            d,
            BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC,
            4,
        );
        let spine = buffer(
            d,
            BufferUsages::STORAGE | BufferUsages::COPY_DST,
            48 * 256 * std::mem::size_of::<scene::Sample>() as u64,
        );
        let strands = buffer(d, BufferUsages::STORAGE | BufferUsages::COPY_DST, 1024 * 16);

        // Compile the v0.4 shaders unchanged. Extra arithmetic in even a
        // disabled branch can change the driver's half-float rounding.
        let shading = |weave: &ShaderModule, light: &ShaderModule| {
            let compute = d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: weave,
                entry_point: Some("weave"),
                compilation_options: Default::default(),
                cache: None,
            });
            let lines = pipeline(
                d,
                weave,
                "strand",
                "fiber",
                TextureFormat::Rgba16Float,
                true,
            );
            let down = pipeline(d, light, "full", "down", TextureFormat::Rgba16Float, false);
            let combine = pipeline(
                d,
                light,
                "full",
                "combine",
                TextureFormat::Rgba8Unorm,
                false,
            );

            Shading {
                compute,
                lines,
                down,
                combine,
            }
        };
        let original = shading(
            &module(include_str!("obsidian_weave.wgsl")),
            &module(concat!(
                include_str!("obsidian_light.wgsl"),
                "\n",
                include_str!("bloom.wgsl")
            )),
        );
        let cinema = shading(&weave, &light);
        Ok(Self {
            geometry: None,
            adapter: name.to_owned(),
            bounds,
            high,
            png,
            device,
            queue,
            original,
            cinema,
            params,
            spine,
            strands,

            targets: None,
            routes: None,
            #[cfg(test)]
            reference_dispatch: false,
            #[cfg(test)]
            dispatch_count: 0,
        })
    }
    fn ensure_capacity(&mut self, points: u32) -> Result<(), String> {
        if points > 4_000_000 {
            return Err("Geometry exceeds the four million point limit.".into());
        }
        if self.geometry.as_ref().is_some_and(|g| g.capacity >= points) {
            return Ok(());
        }
        // Drop both sets of bindings before growing. In-flight commands
        // retain their buffers until completion through wgpu.
        self.geometry = None;
        let capacity = vertex_capacity(points);
        let d = &self.device;
        let vertices = buffer(
            d,
            BufferUsages::STORAGE | BufferUsages::COPY_SRC,
            32 * u64::from(capacity),
        );
        let bind = |shader: &Shading, extended: bool| {
            let Self {
                params,
                spine,
                strands,
                bounds,
                ..
            } = &*self;
            let Shading { compute, lines, .. } = shader;
            let mut resources = vec![
                (0, params.as_entire_binding()),
                (1, spine.as_entire_binding()),
                (2, vertices.as_entire_binding()),
                (4, strands.as_entire_binding()),
            ];
            let mut lines_resources = vec![
                (0, params.as_entire_binding()),
                (3, vertices.as_entire_binding()),
            ];
            if extended {
                resources.push((5, bounds.as_entire_binding()));
                lines_resources.push((6, bounds.as_entire_binding()));
            }
            let compute_bg = group(d, compute.get_bind_group_layout(0), &resources);
            let lines_bg = group(d, lines.get_bind_group_layout(0), &lines_resources);
            Bindings {
                compute_bg,
                lines_bg,
            }
        };
        self.geometry = Some(Geometry {
            capacity,
            original: bind(&self.original, false),
            cinema: bind(&self.cinema, true),
            vertices,
        });
        Ok(())
    }
    fn bindings(&self, output: Output) -> &Bindings {
        let geometry = self.geometry.as_ref().expect("allocate before dispatch");
        if output == Output::Original {
            &geometry.original
        } else {
            &geometry.cinema
        }
    }
    fn shading(&self, output: Output) -> &Shading {
        if output == Output::Original {
            &self.original
        } else {
            &self.cinema
        }
    }
    fn compositor(&self, output: Output) -> &RenderPipeline {
        match output {
            Output::Standard | Output::Original => &self.shading(output).combine,
            Output::Hdr => &self.high,
            Output::Png16 => &self.png,
        }
    }
    fn setup(&self, w: u32, h: u32, output: Output, capacity: u64) -> Targets {
        let d = &self.device;
        let tex = |width, height, format| {
            d.create_texture(&TextureDescriptor {
                label: None,
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::RENDER_ATTACHMENT
                    | TextureUsages::TEXTURE_BINDING
                    | TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let out = tex(w, h, output.format());
        let mut images: Vec<_> = (0..7)
            .map(|i| {
                tex((w >> i).max(1), (h >> i).max(1), TextureFormat::Rgba16Float)
                    .create_view(&Default::default())
            })
            .collect();
        images.push(out.create_view(&Default::default()));
        let smp = d.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let mut groups = Vec::new();
        let view = |i: usize| BindingResource::TextureView(&images[i]);
        for i in 0..6 {
            groups.push(group(
                d,
                self.shading(output).down.get_bind_group_layout(0),
                &[
                    (0, self.params.as_entire_binding()),
                    (1, BindingResource::Sampler(&smp)),
                    (2, view(i)),
                ],
            ));
        }
        groups.push(group(
            d,
            self.compositor(output).get_bind_group_layout(0),
            &[
                (0, self.params.as_entire_binding()),
                (1, BindingResource::Sampler(&smp)),
                (2, view(0)),
                (3, view(1)),
                (4, view(3)),
                (5, view(4)),
                (6, view(6)),
            ],
        ));
        let read = buffer(d, BufferUsages::COPY_DST | BufferUsages::MAP_READ, capacity);
        Targets {
            anchors: [0.; ANCHOR_FLOATS],
            output,
            images,
            out,
            read,
            groups,
        }
    }
    #[cfg(test)]
    pub fn draw(&mut self, s: &Scene, frame: u32) -> Result<Vec<u8>, String> {
        if s.width > 4096 || s.height > 4096 {
            return Err("Use streaming output above 4096 pixels.".into());
        }
        s.validate()?;
        self.draw_preview(s, frame)
    }
    // Input is validated before downsampling. Only the internal viewport may be
    // narrower than the minimum export size.
    #[cfg(test)]
    pub fn draw_preview(&mut self, s: &Scene, frame: u32) -> Result<Vec<u8>, String> {
        self.draw_cancellable_preview(s, frame, &AtomicBool::new(false))
    }
    pub fn draw_cancellable_preview(
        &mut self,
        s: &Scene,
        frame: u32,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        s.visual.validate()?;
        let mut bytes = Vec::new();
        self.render(s, frame, &mut bytes, cancel, Output::Standard, None)?;
        Ok(bytes)
    }
    pub(crate) fn proof(
        &mut self,
        s: &Scene,
        frame: u32,
        cancel: &AtomicBool,
        rect: [u32; 4],
    ) -> Result<Vec<u8>, String> {
        s.validate()?;
        let [x, y, w, h] = rect;
        if w == 0 || h == 0 || x.saturating_add(w) > s.width || y.saturating_add(h) > s.height {
            return Err("Invalid proof bounds".into());
        }
        let mut bytes = Vec::new();
        self.render(s, frame, &mut bytes, cancel, Output::Standard, Some(rect))?;
        Ok(bytes)
    }
    #[cfg(test)]
    pub fn stream(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        s.validate()?;
        self.stream_validated(s, frame, out, cancel)
    }
    pub(crate) fn stream_validated(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.render(s, frame, out, cancel, Output::Standard, None)
    }
    #[cfg(test)]
    pub fn stream16(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &AtomicBool,
        hdr: bool,
    ) -> Result<(), String> {
        s.validate()?;
        self.stream_precision_validated(s, frame, out, cancel, hdr)
    }
    pub(crate) fn stream_precision_validated(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &AtomicBool,
        hdr: bool,
    ) -> Result<(), String> {
        self.render(
            s,
            frame,
            out,
            cancel,
            if hdr { Output::Hdr } else { Output::Png16 },
            None,
        )
    }
    fn render(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &AtomicBool,
        output: Output,
        crop: Option<[u32; 4]>,
    ) -> Result<(), String> {
        let check = || {
            if cancel.load(Ordering::Acquire) {
                Err("Export cancelled")
            } else {
                Ok(())
            }
        };
        check()?;
        if self.adapter != s.visual.gpu {
            *self = Self::for_adapter(&s.visual.gpu)?;
        }
        // Sample the animated shutter once at the centre of the exposure.
        let mid = s.phase(frame);
        let (centre, centre_events) = crate::animate::evaluate_with_events(s, mid);
        let output = if output == Output::Standard
            && s.visual.family == crate::visual::Family::Obsidian
            && !s.visual.auto_frame
            && !centre.finish.fx.active()
            && s.visual.grade == 0
            && s.visual.contrast == 1.
            && s.visual.aperture == 0.
            && s.visual.taper == 0.
            && s.visual.samples() == 1
            && s.live == Default::default()
            && s.volume <= 1.5
            && s.radii.iter().all(|r| *r <= 150.)
            && s.knots
                .iter()
                .all(|p| p.iter().map(|v| v * v).sum::<f32>() <= 900. * 900.)
            && !s
                .animation
                .tracks
                .iter()
                .any(|tr| matches!(tr.channel, 1|15..=19|56..=115))
        {
            Output::Original
        } else {
            output
        };
        let bpp = output.bytes();
        let optics = &centre.visual;
        let samples = optics.samples();
        let spatial = optics.spatial_samples();
        // A time sample shares its CPU spine across spatial jitter and tiles.
        // Keep the centre evaluation for compositing and any exact centre pass.
        let passes: Vec<_> = (0..samples)
            .map(|i| Pass::new(s, optics, frame, i, output))
            .collect();
        let mut prepared = Vec::with_capacity((samples / spatial) as usize);
        for &pass in passes.iter().step_by(spatial as usize) {
            check()?;
            let value = if pass.phase == mid {
                Self::prepare(&centre, centre_events.as_deref(), &pass)
            } else {
                let (animated, events) = crate::animate::evaluate_with_events(s, pass.phase);
                Self::prepare(&animated, events.as_deref(), &pass)
            };
            prepared.push(value);
        }
        prepared
            .last_mut()
            .expect("at least one shutter sample")
            .set_effects(&centre, frame, mid);
        let composite = if optics.shutter > 0. {
            let middle = prepared.len() / 2;
            if prepared.len() % 2 == 1 {
                &prepared[middle].layout
            } else {
                &centre.layout(mid as f32)
            }
        } else {
            &centre
        };
        // Reuse GPU geometry too when no lens or time jitter is required.
        if samples == 1 {
            self.dispatch(&prepared[0], passes[0])?;
        }
        let (tw, th) = tile_shape(&centre, bpp);
        let tiled = tw < s.width || th < s.height;
        let [cx, cy, cw, ch] = crop.unwrap_or([0, 0, s.width, s.height]);
        let px = if tw == s.width { 0 } else { gutter(&centre) };
        let rows = if th == s.height { th } else { th - 512 };
        self.ensure_targets(tw, th, output, [cw.min(tw - px), ch.min(rows)]);
        let labels = &s.finish.labels;
        let mut pending = if labels.enabled
            && !labels.pins.is_empty()
            && !s.fixed_weave
            && s.mode != crate::mapping::Mode::Obsidian
            && labels.source == s.workflow.fingerprint
            && !s.workflow.profile.modules.is_empty()
        {
            let pass = Pass {
                phase: mid,
                lens: [0.; 2],
                pixel: [0.; 2],
                weight: 1.,
                output,
            };
            let extra;
            let sample = if samples == 1 {
                &prepared[0]
            } else {
                let central = if prepared.len() % 2 == 1 {
                    &prepared[prepared.len() / 2]
                } else {
                    extra = Self::prepare(&centre, centre_events.as_deref(), &pass);
                    &extra
                };
                self.dispatch(central, pass)?;
                central
            };
            self.queue_anchors(&sample.layout, mid as f32)?
        } else {
            None
        };
        let mut diagram = None;
        let mut write = |mut pixels: Vec<u8>,
                         y: u32,
                         rows: u32,
                         diagram: &Option<crate::finish::Diagram>|
         -> Result<(), String> {
            check()?;
            if let Some(d) = diagram {
                d.blend(
                    &s.finish.labels,
                    &mut pixels,
                    [y, rows],
                    bpp as usize,
                    output == Output::Hdr,
                    crop,
                )?;
            }
            check()?;
            out.write_all(&pixels).map_err(|e| e.to_string())
        };
        // Geometry depends on the shutter time and lens, but pixel offsets
        // are applied by the vertex shader. Scope reuse to this render only.
        let mut resident = None;
        let mut draw = |rect: [u32; 4],
                        region: [u32; 4],
                        diagram: &mut Option<crate::finish::Diagram>|
         -> Result<Vec<u8>, String> {
            for i in 0..samples {
                check()?;
                let index = (i / spatial) as usize;
                let sample = &prepared[index];
                if samples > 1 {
                    let pass = passes[i as usize];
                    let reuse = sample.layout.visual.aperture == 0. && resident == Some(index);
                    #[cfg(test)]
                    let reuse = reuse && !self.reference_dispatch;
                    if reuse {
                        self.queue.write_buffer(
                            &self.params,
                            17 * 16,
                            bytemuck::cast_slice(&pass.pixel),
                        );
                    } else {
                        self.dispatch(sample, pass)?;
                        // The composite can change uniforms at the end of a tile.
                        resident = (optics.shutter == 0. || prepared.len() > 1).then_some(index);
                    }
                }
                let end = i + 1 == samples;
                let mut layout = &sample.layout;
                if end && optics.shutter > 0. {
                    // Exposure integrates over time. Grade and composite once at the
                    // requested frame, not the last shutter sample.
                    let light = [composite.exposure, composite.bloom];
                    self.queue
                        .write_buffer(&self.params, 12, bytemuck::bytes_of(&(mid as f32)));
                    self.queue
                        .write_buffer(&self.params, 3 * 16, bytemuck::cast_slice(&light));
                    self.queue.write_buffer(
                        &self.params,
                        16 * 16 + 4,
                        bytemuck::bytes_of(&optics.contrast),
                    );
                    let bg = centre.palette[0].map(|b| f32::from(b) / 255.);
                    self.queue
                        .write_buffer(&self.params, 4 * 16, bytemuck::cast_slice(&bg));
                    layout = composite;
                }
                let pixels = self.tile(layout, rect, region, i == 0, end, cancel)?;
                if end {
                    if let Some(anchors) = pending.take() {
                        let target = self.targets.as_ref().ok_or("Missing target")?;
                        *diagram = Self::diagram(s, mid as f32, &anchors, &target.anchors);
                    }
                    return Ok(pixels);
                }
            }
            Err("No samples selected".into())
        };
        if !tiled {
            let pixels = draw([0, 0, s.width, s.height], [cx, cy, cw, ch], &mut diagram)?;
            check()?;
            return write(pixels, 0, s.height, &diagram);
        }
        let mut y = 0;
        while y < cy + ch {
            check()?;
            let top = tile_origin(y, s.height, th, 256);
            let h = rows.min(s.height - y);
            if y + h <= cy {
                y += h;
                continue;
            }
            let iy = y.max(cy);
            let ih = (y + h).min(cy + ch) - iy;
            let mut strip = vec![0u8; (cw * ih * bpp) as usize];
            let mut x = 0;
            while x < cx + cw {
                check()?;

                let left = tile_origin(x, s.width, tw, px);
                let right = if left + tw == s.width {
                    s.width
                } else {
                    left + tw - px
                };
                if right <= cx {
                    x = right;
                    continue;
                }
                let ix = x.max(cx);
                let iw = right.min(cx + cw) - ix;
                let tile = draw([left, top, tw, th], [ix, iy, iw, ih], &mut diagram)?;
                for row in 0..ih {
                    let start = (row * iw * bpp) as usize;
                    let dst = ((row * cw + ix - cx) * bpp) as usize;
                    let len = (iw * bpp) as usize;
                    strip[dst..dst + len].copy_from_slice(&tile[start..start + len]);
                }
                x = right;
            }
            check()?;
            write(strip, y, h, &diagram)?;
            y += h;
        }
        Ok(())
    }
    // Snapshot the centre projection before jittered samples overwrite
    // geometry. The first colour readback maps this small header too.
    fn queue_anchors(&self, s: &Scene, phase: f32) -> Result<Option<Vec<(usize, u64)>>, String> {
        let anchors = s.finish.labels.anchors(
            s,
            &self.routes.as_ref().ok_or("Missing source routes")?.values,
            phase,
        );
        if anchors.is_empty() {
            return Ok(None);
        }
        if anchors.len() > crate::finish::MAX {
            return Err("Too many labels".into());
        }
        let target = self.targets.as_ref().ok_or("Missing diagram target")?;
        let read = &target.read;
        let start = 0;
        let mut enc = self.device.create_command_encoder(&Default::default());
        let geometry = self.geometry.as_ref().ok_or("Missing projected strands")?;
        for (i, (_, offset)) in anchors.iter().enumerate() {
            enc.copy_buffer_to_buffer(&geometry.vertices, *offset, read, start + i as u64 * 8, 8);
        }
        if s.visual.auto_frame {
            enc.copy_buffer_to_buffer(&self.bounds, 0, read, start + anchors.len() as u64 * 8, 4);
        }
        self.queue.submit([enc.finish()]);
        Ok(Some(anchors))
    }
    fn diagram(
        s: &Scene,
        phase: f32,
        anchors: &[(usize, u64)],
        floats: &[f32],
    ) -> Option<crate::finish::Diagram> {
        let scale = if s.visual.auto_frame {
            floats[anchors.len() * 2].max(1.)
        } else {
            1.
        };
        let points = anchors
            .iter()
            .zip(floats.as_chunks::<2>().0.iter())
            .filter_map(|(&(i, _), v)| {
                let x = v[0] / scale + s.width as f32 * 0.5;
                let y = v[1] / scale + s.height as f32 * 0.5;
                ((0.0..s.width as f32).contains(&x) && (0.0..s.height as f32).contains(&y))
                    .then_some((i, [x, y]))
            })
            .collect::<Vec<_>>();
        (!points.is_empty()).then(|| crate::finish::Diagram::new(s, points, phase))
    }
    fn prepare(s: &Scene, events: Option<&[crate::activity::Event]>, pass: &Pass) -> Prepared {
        let phase = pass.phase;
        let (angles, spin) = s.movement(phase);
        let camera = s.camera.uniform(phase);
        let phase = phase as f32;
        let axes = s.corner_axes();
        let mut layout = s.layout(phase);
        layout.motion = angles[3];
        let s = &layout;
        let mut params = [[0f32; 4]; 29];
        let v = &s.visual;
        params[14][2] = pass.output as u8 as f32;
        params[16] = [v.taper, v.contrast, v.grade as f32, v.aperture];
        params[17] = [0., 0., pass.weight, v.focus];
        params[18] = [0., 0., v.family as u8 as f32, v.auto_frame as u8 as f32];
        params[19] = [v.winding[0] as f32, v.winding[1] as f32, 0., 0.];
        params[20] = v.frequency.map(|n| n as f32);
        params[21] = v.amplitude;
        params[22] = v.offset.map(f32::to_radians);
        params[23] = v.harmonic;
        params[15] = camera;
        params[0] = [s.width as f32, s.height as f32, s.scale_px(), phase];
        params[1] = [
            s.steps() as f32,
            s.filaments as f32,
            f32::from_bits(s.seed),
            s.thread,
        ];

        params[14][0] = s.profile_square;
        params[14][1] = match s.background {
            crate::Background::Vignette => 0.,
            crate::Background::Solid => 1.,
            _ => 2.,
        };
        params[2] = angles;
        params[3] = [s.exposure, s.bloom, s.energy, s.scale];
        for (i, col) in s.palette.iter().enumerate() {
            for j in 0..3 {
                params[i + 4][j] = col[j] as f32 / 255.;
            }
        }
        let generated;
        let events = if let Some(events) = events.filter(|_| (0.0..1.0).contains(&pass.phase)) {
            events
        } else {
            generated = s.traffic(phase);
            &generated
        };
        let spine = scene::samples(s, phase, spin, &axes, events);
        Prepared {
            layout,
            params,
            spine,
        }
    }
    fn dispatch(&mut self, sample: &Prepared, pass: Pass) -> Result<(), String> {
        #[cfg(test)]
        {
            self.dispatch_count += 1;
        }
        let s = &sample.layout;
        self.ensure_capacity(s.steps() * s.filaments)?;
        let v = &s.visual;
        let pass_output = pass.output;
        let fixed = s.mode == crate::mapping::Mode::Obsidian || s.fixed_weave;
        if self.routes.as_ref().is_none_or(|k| {
            k.filaments != s.filaments
                || k.live != s.live
                || k.preview_repository != s.preview_repository
                || k.fixed != fixed
                || !std::sync::Arc::ptr_eq(&k.profile, &s.workflow.profile)
        }) {
            let values = s.strands();
            self.queue
                .write_buffer(&self.strands, 0, bytemuck::cast_slice(&values));
            self.routes = Some(RouteKey {
                values,
                profile: s.workflow.profile.clone(),
                filaments: s.filaments,
                fixed,
                live: s.live,
                preview_repository: s.preview_repository,
            });
        }

        let mut params = sample.params;
        params[17][..2].copy_from_slice(&pass.pixel);
        params[18][..2].copy_from_slice(&pass.lens);
        self.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        self.queue
            .write_buffer(&self.spine, 0, bytemuck::cast_slice(&sample.spine));
        let mut enc = self.device.create_command_encoder(&Default::default());
        if v.auto_frame {
            enc.clear_buffer(&self.bounds, 0, None);
        }
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.shading(pass_output).compute);
            pass.set_bind_group(0, &self.bindings(pass_output).compute_bg, &[]);
            pass.dispatch_workgroups((s.steps() * s.filaments).div_ceil(128), 1, 1);
        }
        self.queue.submit([enc.finish()]);
        Ok(())
    }
    fn ensure_targets(&mut self, w: u32, h: u32, output: Output, [cw, ch]: [u32; 2]) {
        let (_, capacity) = transfer(cw, ch, output);
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.out.width() != w || t.out.height() != h || t.output != output)
        {
            self.targets = None;
            self.targets = Some(self.setup(w, h, output, capacity));
        } else if let Some(t) = &mut self.targets
            && t.read.size() != capacity
        {
            t.read = buffer(
                &self.device,
                BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                capacity,
            );
        }
    }
    fn tile(
        &mut self,
        s: &Scene,
        [x, y, w, h]: [u32; 4],
        region: [u32; 4],
        first: bool,
        last: bool,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        let target = self.targets.as_ref().unwrap();
        let output = target.output;
        let tile = [x as i32 as f32, y as i32 as f32, w as f32, h as f32];
        self.queue
            .write_buffer(&self.params, 13 * 16, bytemuck::cast_slice(&tile));
        let mut enc = self.device.create_command_encoder(&Default::default());
        for (i, view) in target.images.iter().enumerate() {
            if !last && i != 0 {
                break;
            }
            if (1..7).contains(&i)
                && s.bloom == 0.
                && !(s.finish.fx.active() && s.finish.fx.levels[4] > 0.)
            {
                continue;
            }
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: if i == 0 && !first {
                            LoadOp::Load
                        } else {
                            LoadOp::Clear(Color::TRANSPARENT)
                        },
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if i == 0 {
                pass.set_pipeline(&self.shading(output).lines);
                pass.set_bind_group(0, &self.bindings(output).lines_bg, &[]);
                pass.draw(0..(s.steps() + 1) * 2, 0..s.filaments);
            } else {
                pass.set_pipeline(if i == 7 {
                    self.compositor(output)
                } else {
                    &self.shading(output).down
                });
                pass.set_bind_group(0, &target.groups[i - 1], &[]);
                pass.draw(0..3, 0..1);
            }
        }
        if !last {
            self.queue.submit([enc.finish()]);
            return Ok(Vec::new());
        }
        let mut src = target.out.as_image_copy();
        src.origin = Origin3d {
            x: region[0] - x,
            y: region[1] - y,
            z: 0,
        };
        let [x, y, w, h] = region;
        let (stride, used) = transfer(w, h, output);
        enc.copy_texture_to_buffer(
            src,
            TexelCopyBufferInfo {
                buffer: &target.read,
                layout: TexelCopyBufferLayout {
                    offset: PIXEL_OFFSET,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        target.read.map_async(MapMode::Read, ..used, move |r| {
            let _ = tx.send(r);
        });
        if let Err(e) = wait_for_readback(cancel, &rx, || {
            self.device
                .poll(PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_millis(20)),
                })
                .map(|_| ())
        }) {
            // Retire the pending map. A later export gets a fresh staging
            // buffer even if this callback is still queued by the driver.
            self.targets = None;
            return Err(e);
        }
        let mut data = Vec::with_capacity((w * h * output.bytes()) as usize);
        {
            let bytes = target
                .read
                .get_mapped_range(..used)
                .map_err(|e| e.to_string())?;
            let anchors: [f32; ANCHOR_FLOATS] =
                bytemuck::pod_read_unaligned(&bytes[..ANCHOR_FLOATS * 4]);
            for row in bytes[PIXEL_OFFSET as usize..].chunks_exact(stride as usize) {
                data.extend_from_slice(&row[..(w * output.bytes()) as usize]);
            }
            drop(bytes);
            target.read.unmap();
            self.targets.as_mut().unwrap().anchors = anchors;
        }
        if s.background == crate::Background::Picture
            && let Some(pic) = &s.picture
        {
            if output.bytes() == 4 {
                pic.blend(s, &mut data, x as i32, y as i32, w);
            } else {
                // Sample the backdrop independently to preserve the precision
                // of the foreground, including highlights above white.
                let mut row = vec![0u8; w as usize * 4];
                for (j, scanline) in data.chunks_exact_mut(w as usize * 8).enumerate() {
                    row.fill(0);
                    pic.blend(s, &mut row, x as i32, y as i32 + j as i32, w);
                    for (pixel, bg) in scanline
                        .as_chunks_mut::<8>()
                        .0
                        .iter_mut()
                        .zip(row.as_chunks::<4>().0.iter())
                    {
                        blend16(pixel, bg, output);
                    }
                }
            }
        }
        if output == Output::Png16 {
            for channel in data.as_chunks_mut::<2>().0 {
                channel.swap(0, 1);
            }
        }
        Ok(data)
    }
}

fn wait_for_readback(
    cancel: &AtomicBool,
    rx: &std::sync::mpsc::Receiver<Result<(), BufferAsyncError>>,
    mut poll: impl FnMut() -> Result<(), PollError>,
) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(65);
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Export cancelled".into());
        }
        if Instant::now() >= deadline {
            return Err("GPU readback timed out".into());
        }
        match poll() {
            Err(PollError::Timeout) => continue,
            Err(e) => return Err(e.to_string()),
            Ok(()) => {}
        }
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(mapped) => return mapped.map_err(|e| e.to_string()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[test]
fn readback_checks_cancellation_during_driver_waits() {
    let cancel = AtomicBool::new(false);
    let (_tx, rx) = std::sync::mpsc::channel();
    let mut polls = 0;
    let result = wait_for_readback(&cancel, &rx, || {
        polls += 1;
        assert!(polls <= 2);
        if polls == 2 {
            cancel.store(true, Ordering::Release);
        }
        Err(PollError::Timeout)
    });
    assert_eq!(result, Err("Export cancelled".to_owned()));
}
#[test]
fn geometry_storage_grows_and_rebinds_both_shaders() {
    let _guard = test_adapter();
    let mut r = Renderer::new().unwrap();
    assert!(r.geometry.is_none());
    assert_eq!(vertex_capacity(4_000_000), 4_000_000);
    assert!(r.ensure_capacity(4_000_001).is_err());
    let mut s = Scene {
        width: 320,
        height: 180,
        filaments: 32,
        samples: 32,
        ..Default::default()
    };
    let first = r.draw(&s, 0).unwrap();
    let small = r.geometry.as_ref().unwrap().capacity;
    s.visual.auto_frame = true;
    s.filaments = 400;
    let grown = r.draw(&s, 0).unwrap();
    assert_ne!(grown, first);
    assert!(r.geometry.as_ref().unwrap().capacity > small);
    r.ensure_capacity(4_000_000).unwrap();
    assert_eq!(r.geometry.as_ref().unwrap().capacity, 4_000_000);
    assert_eq!(r.draw(&s, 0).unwrap(), grown);
    let cancel = AtomicBool::new(true);
    r.ensure_targets(320, 180, Output::Standard, [320, 180]);
    assert!(
        r.tile(&s, [0, 0, 320, 180], [0, 0, 320, 180], true, true, &cancel)
            .is_err()
    );
    assert!(r.targets.is_none());
    assert_eq!(r.draw(&s, 0).unwrap(), grown);
    s.visual.auto_frame = false;
    s.filaments = 32;
    assert_eq!(r.draw(&s, 0).unwrap(), first);
}

fn blend16(pixel: &mut [u8], bg: &[u8], output: Output) {
    use half::f16;
    let alpha = u16::from_le_bytes([pixel[6], pixel[7]]);
    for (channel, back) in pixel[..6].as_chunks_mut::<2>().0.iter_mut().zip(bg) {
        let raw = u16::from_le_bytes([channel[0], channel[1]]);
        let b = f32::from(*back) / 255.;
        let value = if output == Output::Hdr {
            let high = f16::from_bits(raw).to_f32();
            let a = f16::from_bits(alpha).to_f32();
            f16::from_f32((high + b.powf(2.2) * (1. - a)).min(65504.)).to_bits()
        } else {
            let a = f32::from(alpha) / 65535.;
            (f32::from(raw) * a + b * 65535. * (1. - a)).round() as u16
        };
        channel.copy_from_slice(&value.to_le_bytes());
    }
    let opaque = if output == Output::Hdr {
        f16::ONE.to_bits()
    } else {
        u16::MAX
    };
    pixel[6..8].copy_from_slice(&opaque.to_le_bytes());
}

#[test]
fn tiles_align_with_full_frame() {
    let _adapter = crate::gpu::test_adapter();
    let mut r = Renderer::new().unwrap();
    let s = Scene {
        width: 1920,
        height: 1088,
        ..Default::default()
    };
    let full = r.draw(&s, 51).unwrap();
    r.ensure_targets(1024, 960, Output::Original, [1024, 960]);
    let cut = r
        .tile(
            &s,
            [384, 64, 1024, 960],
            [384, 64, 1024, 960],
            true,
            true,
            &AtomicBool::new(false),
        )
        .unwrap();
    let mut err = 0u64;
    for y in 256..704 {
        let src = ((y + 64) * 1920 + 384 + 256) * 4;
        let dst = (y * 1024 + 256) * 4;
        for x in 0..512 * 4 {
            err += full[src + x].abs_diff(cut[dst + x]) as u64;
        }
    }
    assert!(err < 512 * 448 / 2, "tile drift {err}");
}

#[test]
#[ignore = "manual 8K benchmark"]
fn render_benchmark() {
    let _adapter = crate::gpu::test_adapter();
    let mut r = Renderer::new().unwrap();
    let s = Scene {
        width: 7680,
        height: 4320,
        ..Default::default()
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut frames = vec![];
    for f in 0..7 {
        let t = std::time::Instant::now();
        r.stream(&s, f, &mut std::io::sink(), &cancel).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.;
        if f > 0 {
            frames.push(ms);
        }
        println!("frame {f} {ms:.2} ms");
    }
    frames.sort_by(f64::total_cmp);
    println!("median {:.2} ms", (frames[2] + frames[3]) / 2.);
    if let Ok(file) = std::env::var("CT_BENCH_FRAME") {
        r.stream(&s, 42, &mut std::fs::File::create(file).unwrap(), &cancel)
            .unwrap();
    }
}

// Integration tests share a single physical adapter. Avoid creating a full set
// of GPU devices per test thread when the harness runs on many CPU cores.
#[cfg(test)]
pub(crate) fn test_adapter() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests050 {
    use super::*;
    use crate::visual::{Family, Visual};

    #[test]
    fn optics_guard_budget_and_lens_constraints() {
        let mut v = Visual::default();
        assert_eq!(v.tile_limit(), 4096);
        v.budget = 192;
        assert!(v.tile_limit() < 2048 && v.tile_limit().is_multiple_of(64));
        v.aperture = 3.;
        assert_eq!(v.samples(), 4);
        v.spatial = 0;
        assert!(v.validate().is_err());
        v.spatial = 2;
        v.temporal = u32::MAX;
        assert!(v.validate().is_err());
    }
    #[test]
    fn closed_families_and_exposure() {
        let _guard = test_adapter();
        let mut r = Renderer::new().unwrap();
        let mut s = Scene {
            width: 320,
            height: 180,
            samples: 36,
            filaments: 64,
            ..Scene::default()
        };
        let mut seen = std::collections::HashSet::new();
        s.visual.auto_frame = true;
        for family in Family::ALL {
            s.visual.family = family;
            let data = r.draw(&s, 0).unwrap();
            assert!(
                data.as_chunks::<4>().0.iter().any(|px| px[1] > 50),
                "{family:?}"
            );
            assert_eq!(data, r.draw(&s, s.count()).unwrap());
            assert!(seen.insert(data), "{family:?}");
        }
        s.visual.family = Family::Obsidian;
        let reference = r.draw(&s, 0).unwrap();
        s.visual.aperture = 6.;
        let lens = r.draw(&s, 0).unwrap();
        assert_ne!(reference, lens);
        s.visual.shutter = 180.;
        s.visual.spatial = 2;
        let blurred = r.draw(&s, 0).unwrap();
        assert_ne!(lens, blurred);
        assert_eq!(blurred, r.draw(&s, s.count()).unwrap());
    }
    #[test]
    fn camera_preview_and_export_match_at_output_size() {
        let _guard = test_adapter();
        let mut r = Renderer::new().unwrap();
        let mut scene = Scene {
            width: 480,
            height: 270,
            reverse: true,
            ..Default::default()
        };
        scene.visual.auto_frame = true;
        scene.visual.family = Family::Hyperbolic;
        scene.camera.view = [31.47, 43.66, 1.25];
        scene.animation.pilot = 0.6;
        scene.animation.react = 0.4;
        scene.animation.ramp = 0.25;
        for f in [0, scene.count() / 3, scene.count() - 1] {
            let preview = r.draw_preview(&scene, f).unwrap();
            let mut frame = Vec::new();
            r.stream(&scene, f, &mut frame, &AtomicBool::new(false))
                .unwrap();
            assert!(preview == frame, "frame {f}");
        }
    }
    #[test]
    fn fitted_camera_zoom_changes_visible_extent() {
        let _guard = test_adapter();
        let mut renderer = Renderer::new().unwrap();
        let mut scene = Scene {
            width: 480,
            height: 270,
            background: crate::Background::Transparent,
            bloom: 0.,
            scale: 2.,
            ..Scene::default()
        };
        scene.visual.family = Family::Hyperbolic;
        scene.visual.auto_frame = true;
        scene.camera.view = [31.47, 43.66, 1.];
        // Measure coverage, since the colour ramp alone can change with zoom.
        let mut extent = |zoom| {
            scene.camera.view[2] = zoom;
            let pixels = renderer.draw(&scene, 0).unwrap();
            let mut radius = 0_f32;
            for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if pixel[3] > 10 {
                    let x = (i % 480) as f32 - 239.5;
                    let y = (i / 480) as f32 - 134.5;
                    radius = radius.max((x / 240.).abs()).max((y / 135.).abs());
                }
            }
            radius
        };
        let base = extent(1.);
        let half = extent(0.5);
        let close = extent(1.5);
        assert!(base > 0.85 && base < 0.98, "{base}");
        assert!((half / base - 0.5).abs() < 0.04, "{half} / {base}");
        assert!(close > base + 0.02, "{close} vs {base}");
    }
    #[test]
    fn imported_strands_clear_all_edges() {
        let _guard = test_adapter();
        let mut renderer = Renderer::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.rs"), "fn main(){ main() }").unwrap();
        let mut scene = Scene {
            background: crate::Background::Transparent,
            bloom: 0.,
            scale: 2.,
            ..Scene::default()
        };
        crate::live::apply(&mut scene, crate::activity::scan(dir.path()).unwrap());
        for (w, h) in [(480, 270), (270, 480), (320, 320)] {
            scene.width = w;
            scene.height = h;
            for i in 0..12 {
                let data = renderer.draw(&scene, scene.count() * i / 12).unwrap();
                let pixels = data.as_chunks::<4>().0;
                assert!(pixels.iter().any(|p| p[3] > 10));
                for (idx, pixel) in pixels.iter().enumerate() {
                    let x = idx as u32 % w;
                    let y = idx as u32 / w;
                    if x < 3 || y < 3 || x >= w - 3 || y >= h - 3 {
                        assert_eq!(pixel[3], 0, "{w}x{h} sample {i} edge {x},{y}");
                    }
                }
            }
        }
    }
    #[test]
    fn native_precision_and_alpha() {
        let _guard = test_adapter();
        let mut r = Renderer::new().unwrap();
        let s = Scene {
            width: 320,
            height: 180,
            background: crate::Background::Transparent,
            bloom: 0.,
            exposure: 3.,
            ..Scene::default()
        };
        let mut raw = Vec::new();
        let cancel = AtomicBool::new(false);
        r.stream16(&s, 42, &mut raw, &cancel, false).unwrap();
        assert_eq!(raw.len(), 320 * 180 * 8);
        assert!(raw.as_chunks::<2>().0.iter().any(|c| c[0] != c[1]));
        raw.clear();
        r.stream16(&s, 42, &mut raw, &cancel, true).unwrap();
        assert_eq!(raw.len(), 320 * 180 * 8);
        let values: Vec<_> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| half::f16::from_le_bytes([c[0], c[1]]).to_f32())
            .collect();
        assert!(values.iter().all(|v| v.is_finite()));
        assert!(values.iter().any(|&v| v > 1.));
        assert!(values.as_chunks::<4>().0.iter().any(|c| c[3] == 0.));
    }
}

#[test]
fn shutter_uses_centre_for_backdrop() {
    let _guard = test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut s = Scene {
        width: 128,
        height: 96,
        exposure: 0.,
        background: crate::Background::Solid,
        ..Default::default()
    };
    s.visual.temporal = 2;
    s.visual.shutter = 360.;
    s.animation.tracks = std::sync::Arc::new(vec![crate::animate::Track {
        channel: 29,
        ease: crate::camera::Ease::Linear,
        keys: vec![[0., 10.], [1. / s.count() as f64, 255.]],
    }]);
    let frame = r.draw(&s, 0).unwrap();
    assert_eq!(frame[0], 10);
    assert_eq!(frame, r.draw(&s, s.count()).unwrap());
}

#[cfg(test)]
#[path = "render_finish_tests.rs"]
mod render_finish_tests;

#[test]
fn spatial_jitter_reuses_only_identical_geometry() {
    let _guard = test_adapter();
    let mut renderer = Renderer::new().unwrap();
    let mut scene = Scene {
        width: 480,
        height: 270,
        ..Default::default()
    };
    scene.visual.spatial = 4;
    scene.visual.temporal = 2;
    for (shutter, aperture, count) in [(0., 0., 1), (120., 0., 2), (0., 1., 4)] {
        scene.visual.shutter = shutter;
        scene.visual.aperture = aperture;
        renderer.reference_dispatch = true;
        let reference = renderer.draw(&scene, 9).unwrap();
        renderer.reference_dispatch = false;
        renderer.dispatch_count = 0;
        let result = renderer.draw(&scene, 9).unwrap();
        assert_eq!(renderer.dispatch_count, count);
        assert!(reference == result, "shutter={shutter} aperture={aperture}");
    }
}
