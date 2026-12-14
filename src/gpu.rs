use crate::scene::{self, Scene};
use wgpu::*;
pub struct Renderer {
    device: Device,
    queue: Queue,
    compute: ComputePipeline,
    lines: RenderPipeline,
    down: RenderPipeline,
    combine: RenderPipeline,
    params: Buffer,
    spine: Buffer,
    strands: Buffer,
    compute_bg: BindGroup,
    lines_bg: BindGroup,
    targets: Option<Targets>,
    routes: Option<(std::sync::Arc<crate::structure::Profile>, u32, bool)>,
}
struct Targets {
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
        let instance = Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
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
        let compute = d.create_compute_pipeline(&ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &weave,
            entry_point: Some("weave"),
            compilation_options: Default::default(),
            cache: None,
        });
        let lines = pipeline(
            d,
            &weave,
            "strand",
            "fiber",
            TextureFormat::Rgba16Float,
            true,
        );
        let down = pipeline(d, &light, "full", "down", TextureFormat::Rgba16Float, false);
        let combine = pipeline(
            d,
            &light,
            "full",
            "combine",
            TextureFormat::Rgba8Unorm,
            false,
        );
        let params = buffer(d, BufferUsages::UNIFORM | BufferUsages::COPY_DST, 16 * 16);
        let spine = buffer(
            d,
            BufferUsages::STORAGE | BufferUsages::COPY_DST,
            48 * 256 * std::mem::size_of::<scene::Sample>() as u64,
        );
        let strands = buffer(d, BufferUsages::STORAGE | BufferUsages::COPY_DST, 1024 * 16);
        let vertices = buffer(d, BufferUsages::STORAGE, 32 * 4000000);
        let compute_bg = group(
            d,
            compute.get_bind_group_layout(0),
            &[
                (0, params.as_entire_binding()),
                (1, spine.as_entire_binding()),
                (2, vertices.as_entire_binding()),
                (4, strands.as_entire_binding()),
            ],
        );
        let lines_bg = group(
            d,
            lines.get_bind_group_layout(0),
            &[
                (0, params.as_entire_binding()),
                (3, vertices.as_entire_binding()),
            ],
        );
        Ok(Self {
            device,
            queue,
            compute,
            lines,
            down,
            combine,
            params,
            spine,
            strands,
            compute_bg,
            lines_bg,
            targets: None,
            routes: None,
        })
    }
    fn setup(&self, w: u32, h: u32) -> Targets {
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
        let out = tex(w, h, TextureFormat::Rgba8Unorm);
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
                self.down.get_bind_group_layout(0),
                &[(1, BindingResource::Sampler(&smp)), (2, view(i))],
            ));
        }
        groups.push(group(
            d,
            self.combine.get_bind_group_layout(0),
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
        let stride = (w * 4).next_multiple_of(256);
        let read = buffer(
            d,
            BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            (stride * h) as u64,
        );
        Targets {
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
        let layout = self.prepare(s, frame);
        self.tile(&layout, [0, 0, s.width, s.height])
    }
    pub fn stream(
        &mut self,
        s: &Scene,
        frame: u32,
        out: &mut impl std::io::Write,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        s.validate()?;
        let check = || {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                Err("Export cancelled")
            } else {
                Ok(())
            }
        };
        check()?;
        if s.width <= 4096 && s.height <= 4096 {
            let data = self.draw_preview(s, frame)?;
            check()?;
            return out.write_all(&data).map_err(|e| e.to_string());
        }
        // A 256px apron covers all six blur levels. All tile origins and extents
        // are multiples of 64 so mip texels and noise share the global pixel grid.
        let rows = if s.width > 16384 { 1024 } else { 2048 };
        let tw = if s.width > 4096 { 4096 } else { s.width };
        let th = rows + 512;
        let layout = self.prepare(s, frame);
        let mut y = 0;
        while y < s.height {
            check()?;
            let h = rows.min(s.height - y);
            let mut strip = vec![0u8; (s.width * h * 4) as usize];
            let mut x = 0;
            while x < s.width {
                check()?;
                let px = if tw == s.width { 0 } else { 256u32 };
                let w = (tw - 2 * px).min(s.width - x);
                let tile = self.tile(&layout, [x.wrapping_sub(px), y.wrapping_sub(256), tw, th])?;
                for row in 0..h {
                    let start = (((row + 256) * tw + px) * 4) as usize;
                    let dst = ((row * s.width + x) * 4) as usize;
                    strip[dst..dst + (w * 4) as usize]
                        .copy_from_slice(&tile[start..start + (w * 4) as usize]);
                }
                x += w;
            }
            check()?;
            out.write_all(&strip).map_err(|e| e.to_string())?;
            y += h;
        }
        Ok(())
    }
    fn prepare(&mut self, s: &Scene, frame: u32) -> Scene {
        let phase = s.phase(frame);
        let (angles, spin) = s.movement(phase);
        let camera = s.camera.uniform(phase);
        let phase = phase as f32;
        let axes = s.corner_axes();
        let mut layout = s.layout(phase);
        layout.motion = angles[3];
        let s = &layout;
        let fixed = s.mode == crate::mapping::Mode::Obsidian || s.fixed_weave;
        if self.routes.as_ref().is_none_or(|(profile, n, flat)| {
            *n != s.filaments
                || *flat != fixed
                || !std::sync::Arc::ptr_eq(profile, &s.workflow.profile)
        }) {
            self.queue
                .write_buffer(&self.strands, 0, bytemuck::cast_slice(&s.strands()));
            self.routes = Some((s.workflow.profile.clone(), s.filaments, fixed));
        }
        let mut params = [[0f32; 4]; 16];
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
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.compute);
            pass.set_bind_group(0, &self.compute_bg, &[]);
            pass.dispatch_workgroups((s.steps() * s.filaments).div_ceil(128), 1, 1);
        }
        self.queue.submit([enc.finish()]);
        layout
    }
    fn tile(&mut self, s: &Scene, [x, y, w, h]: [u32; 4]) -> Result<Vec<u8>, String> {
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.out.width() != w || t.out.height() != h)
        {
            self.targets = None;
            self.targets = Some(self.setup(w, h));
        }
        let target = self.targets.as_ref().unwrap();
        let tile = [x as i32 as f32, y as i32 as f32, w as f32, h as f32];
        self.queue
            .write_buffer(&self.params, 13 * 16, bytemuck::cast_slice(&tile));
        let mut enc = self.device.create_command_encoder(&Default::default());
        for (i, view) in target.images.iter().enumerate() {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if i == 0 {
                pass.set_pipeline(&self.lines);
                pass.set_bind_group(0, &self.lines_bg, &[]);
                pass.draw(0..(s.steps() + 1) * 2, 0..s.filaments);
            } else {
                pass.set_pipeline(if i == 7 { &self.combine } else { &self.down });
                pass.set_bind_group(0, &target.groups[i - 1], &[]);
                pass.draw(0..3, 0..1);
            }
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
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        {
            let bytes = target
                .read
                .get_mapped_range(..)
                .map_err(|e| e.to_string())?;
            for row in bytes.chunks_exact(target.stride as usize) {
                data.extend_from_slice(&row[..(w * 4) as usize]);
            }
        }
        target.read.unmap();
        if s.background == crate::Background::Picture
            && let Some(pic) = &s.picture
        {
            pic.blend(s, &mut data, x as i32, y as i32, w);
        }
        Ok(data)
    }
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
    let cut = r.tile(&s, [384, 64, 1024, 960]).unwrap();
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
