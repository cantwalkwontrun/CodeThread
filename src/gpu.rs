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
    profile: std::sync::Arc<crate::structure::Profile>,
    filaments: u32,
    fixed: bool,
    live: crate::live::Live,
}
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
    compute_bg: BindGroup,
    lines_bg: BindGroup,
}
pub struct Renderer {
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
}
struct Targets {
    output: Output,
    images: Vec<TextureView>,
    out: Texture,
    read: Buffer,
    stride: u32,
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
    pub fn new() -> Result<Self, String> {
        Self::for_adapter("")
    }
    fn for_adapter(name: &str) -> Result<Self, String> {
        let instance = Instance::default();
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
        let light = module(include_str!("light.wgsl"));
        let high = pipeline(d, &light, "full", "combine", Output::Hdr.format(), false);
        let png = pipeline(d, &light, "full", "png16", Output::Png16.format(), false);
        let params = buffer(d, BufferUsages::UNIFORM | BufferUsages::COPY_DST, 24 * 16);
        let bounds = buffer(d, BufferUsages::STORAGE | BufferUsages::COPY_DST, 4);
        let spine = buffer(
            d,
            BufferUsages::STORAGE | BufferUsages::COPY_DST,
            48 * 256 * std::mem::size_of::<scene::Sample>() as u64,
        );
        let strands = buffer(d, BufferUsages::STORAGE | BufferUsages::COPY_DST, 1024 * 16);
        let vertices = buffer(d, BufferUsages::STORAGE, 32 * 4000000);
        // Compile the v0.4 shaders unchanged. Extra arithmetic in even a
        // disabled branch can change the driver's half-float rounding.
        let shading = |weave: &ShaderModule, light: &ShaderModule, extended: bool| {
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
            Shading {
                compute,
                lines,
                down,
                combine,
                compute_bg,
                lines_bg,
            }
        };
        let original = shading(
            &module(include_str!("obsidian_weave.wgsl")),
            &module(include_str!("obsidian_light.wgsl")),
            false,
        );
        let cinema = shading(&weave, &light, true);
        Ok(Self {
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
        })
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
    fn setup(&self, w: u32, h: u32, output: Output) -> Targets {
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
                &[(1, BindingResource::Sampler(&smp)), (2, view(i))],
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
        let stride = (w * output.bytes()).next_multiple_of(256);
        let read = buffer(
            d,
            BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            (stride * h) as u64,
        );
        Targets {
            output,
            images,
            out,
            read,
            stride,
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
    pub fn draw_preview(&mut self, s: &Scene, frame: u32) -> Result<Vec<u8>, String> {
        s.visual.validate()?;
        let mut bytes = Vec::new();
        self.render(
            s,
            frame,
            &mut bytes,
            &AtomicBool::new(false),
            Output::Standard,
        )?;
        Ok(bytes)
    }
    pub fn stream(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        s.validate()?;
        self.render(s, frame, out, cancel, Output::Standard)
    }
    pub fn stream16(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &AtomicBool,
        hdr: bool,
    ) -> Result<(), String> {
        s.validate()?;
        self.render(
            s,
            frame,
            out,
            cancel,
            if hdr { Output::Hdr } else { Output::Png16 },
        )
    }
    fn render(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &AtomicBool,
        output: Output,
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
        let limit = s.visual.tile_limit();
        let output = if output == Output::Standard
            && s.visual.family == crate::visual::Family::Obsidian
            && !s.visual.auto_frame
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
        // Sample the animated shutter once at the centre of the exposure.
        let centre = crate::animate::evaluate(s, s.phase(frame));
        let centre = if centre.visual.shutter > 0. {
            centre.layout(s.phase(frame) as f32)
        } else {
            centre
        };
        let optics = &centre.visual;
        let samples = optics.samples();
        // Reuse projected geometry across tiles unless a lens or time
        // integration pass needs new vertices. Tiles share a 64px mip grid.
        let cached =
            (samples == 1).then(|| self.prepare(s, Pass::new(s, optics, frame, 0, output)));
        let mut draw = |rect: [u32; 4]| -> Result<Vec<u8>, String> {
            if let Some(layout) = &cached {
                return self.tile(layout, rect, output, true, true);
            }
            for i in 0..samples {
                check()?;
                let mut layout = self.prepare(s, Pass::new(s, optics, frame, i, output));
                let end = i + 1 == samples;
                if end && optics.shutter > 0. {
                    // Exposure integrates over time. Grade and composite once at the
                    // requested frame, not the last shutter sample.
                    let light = [centre.exposure, centre.bloom];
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
                    layout.picture_opacity = centre.picture_opacity;
                    layout.palette[0] = centre.palette[0];
                }
                let pixels = self.tile(&layout, rect, output, i == 0, end)?;
                if end {
                    return Ok(pixels);
                }
            }
            Err("No samples selected".into())
        };
        if s.width <= limit && s.height <= limit {
            let pixels = draw([0, 0, s.width, s.height])?;
            check()?;
            return out.write_all(&pixels).map_err(|e| e.to_string());
        }
        let rows = (if s.width > 16384 || bpp == 8 {
            1024
        } else {
            2048
        })
        .min(limit - 512);
        let tw = s.width.min(limit);
        let th = rows + 512;
        let mut y = 0;
        while y < s.height {
            check()?;
            let h = rows.min(s.height - y);
            let mut strip = vec![0u8; (s.width * h * bpp) as usize];
            let mut x = 0;
            while x < s.width {
                check()?;
                let px = if tw == s.width { 0 } else { 256u32 };
                let w = (tw - 2 * px).min(s.width - x);
                let tile = draw([x.wrapping_sub(px), y.wrapping_sub(256), tw, th])?;
                for row in 0..h {
                    let start = (((row + 256) * tw + px) * bpp) as usize;
                    let dst = ((row * s.width + x) * bpp) as usize;
                    let len = (w * bpp) as usize;
                    strip[dst..dst + len].copy_from_slice(&tile[start..start + len]);
                }
                x += w;
            }
            check()?;
            out.write_all(&strip).map_err(|e| e.to_string())?;
            y += h;
        }
        Ok(())
    }
    fn prepare(&mut self, source: &Scene, pass: Pass) -> Scene {
        let pass_output = pass.output;
        let phase = pass.phase;
        let s = &crate::animate::evaluate(source, phase);
        let (angles, spin) = s.movement(phase);
        let camera = s.camera.uniform(phase);
        let phase = phase as f32;
        let axes = s.corner_axes();
        let mut layout = s.layout(phase);
        layout.motion = angles[3];
        let s = &layout;
        let fixed = s.mode == crate::mapping::Mode::Obsidian || s.fixed_weave;
        if self.routes.as_ref().is_none_or(|k| {
            k.filaments != s.filaments
                || k.live != s.live
                || k.fixed != fixed
                || !std::sync::Arc::ptr_eq(&k.profile, &s.workflow.profile)
        }) {
            self.queue
                .write_buffer(&self.strands, 0, bytemuck::cast_slice(&s.strands()));
            self.routes = Some(RouteKey {
                profile: s.workflow.profile.clone(),
                filaments: s.filaments,
                fixed,
                live: s.live,
            });
        }
        let mut params = [[0f32; 4]; 24];
        let v = &s.visual;
        params[14][2] = pass.output as u8 as f32;
        params[16] = [v.taper, v.contrast, v.grade as f32, v.aperture];
        params[17] = [pass.pixel[0], pass.pixel[1], pass.weight, v.focus];
        params[18] = [
            pass.lens[0],
            pass.lens[1],
            v.family as u8 as f32,
            v.auto_frame as u8 as f32,
        ];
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
        self.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        self.queue.write_buffer(
            &self.spine,
            0,
            bytemuck::cast_slice(&scene::samples(s, phase, spin, &axes)),
        );
        let mut enc = self.device.create_command_encoder(&Default::default());
        if v.auto_frame {
            enc.clear_buffer(&self.bounds, 0, None);
        }
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.shading(pass_output).compute);
            pass.set_bind_group(0, &self.shading(pass_output).compute_bg, &[]);
            pass.dispatch_workgroups((s.steps() * s.filaments).div_ceil(128), 1, 1);
        }
        self.queue.submit([enc.finish()]);
        layout
    }
    fn tile(
        &mut self,
        s: &Scene,
        [x, y, w, h]: [u32; 4],
        output: Output,
        first: bool,
        last: bool,
    ) -> Result<Vec<u8>, String> {
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.out.width() != w || t.out.height() != h || t.output != output)
        {
            self.targets = None;
            self.targets = Some(self.setup(w, h, output));
        }
        let target = self.targets.as_ref().unwrap();
        let tile = [x as i32 as f32, y as i32 as f32, w as f32, h as f32];
        self.queue
            .write_buffer(&self.params, 13 * 16, bytemuck::cast_slice(&tile));
        let mut enc = self.device.create_command_encoder(&Default::default());
        for (i, view) in target.images.iter().enumerate() {
            if !last && i != 0 {
                break;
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
                pass.set_bind_group(0, &self.shading(output).lines_bg, &[]);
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
        enc.copy_texture_to_buffer(
            target.out.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &target.read,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.stride),
                    rows_per_image: None,
                },
            },
            target.out.size(),
        );
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        target.read.map_async(MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(60)),
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let mut data = Vec::with_capacity((w * h * output.bytes()) as usize);
        {
            let bytes = target
                .read
                .get_mapped_range(..)
                .map_err(|e| e.to_string())?;
            for row in bytes.chunks_exact(target.stride as usize) {
                data.extend_from_slice(&row[..(w * output.bytes()) as usize]);
            }
        }
        target.read.unmap();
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
    let cut = r
        .tile(&s, [384, 64, 1024, 960], Output::Original, true, true)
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
