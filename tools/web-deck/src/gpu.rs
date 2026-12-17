//! The glass on WebGPU thru wgpu: the squares in one atlas texture, the circles in a buffer as long as the deck, the front (the trim, the helm, the console, the drawer) and the ground (the wallpaper, or the attest screen) each in a texture the canvas's size, and one pass that composes them front to back (shader.wgsl).
//! Nothing is drawn on the CPU here: the faces paint their squares (the device's pucks do the same), and every pixel of the canvas is the GPU's.

use crate::deck::{Deck, Puck};

/// One circle as the shader reads it (shader.wgsl `Circle`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Circle {
    centre: [f32; 2],
    radius: f32,
    scale: f32,
    origin: [f32; 2],
    side: f32,
    pad: f32,
}

/// The shader's `Deck`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    field: [f32; 4],
    count: u32,
    dim: f32,
    inset: f32,
    pad: u32,
    /// The plane's turn, (cos, sin), and the struct's length made a multiple of 16 bytes.
    turn: [f32; 2],
    pad2: [f32; 2],
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    circles: wgpu::Buffer,
    /// How many circles `circles` holds.
    room: usize,
    atlas: wgpu::Texture,
    /// The ground, the canvas's size.
    ground: wgpu::Texture,
    /// The front, the canvas's size.
    front: wgpu::Texture,
    /// The body, the canvas's size, and the glass in it: its size and how far in it starts.
    body: wgpu::Texture,
    glass: (u32, u32),
    inset: u32,
    bind: wgpu::BindGroup,
}

impl Gpu {
    /// WebGPU on `canvas`, `w` by `h` pixels with the glass `inset` pixels in from each edge, or why not, in words for the page.
    pub async fn new(canvas: web_sys::HtmlCanvasElement, w: u32, h: u32, inset: u32) -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::BROWSER_WEBGPU, ..Default::default() });
        let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas)).map_err(|e| format!("no surface on the canvas: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::default(), compatible_surface: Some(&surface), force_fallback_adapter: false })
            .await
            .map_err(|e| format!("this browser offers no WebGPU adapter: {e}"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor { label: Some("deck"), required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()), ..Default::default() })
            .await
            .map_err(|e| format!("no WebGPU device: {e}"))?;
        // The canvas takes the shader's sRGB values as they are: a format that would encode them again is asked for without its sRGB half.
        let format = surface.get_capabilities(&adapter).formats.first().copied().ok_or("the canvas offers no format")?.remove_srgb_suffix();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            // Outside the body's curve the canvas is empty and the page shows.
            alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("deck"), source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()) });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("deck"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
                entry(2, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(3, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(4, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(5, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("deck"), bind_group_layouts: &[&layout], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("deck"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("deck"), size: core::mem::size_of::<Uniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let circles = Self::circle_buffer(&device, 1);
        let atlas = Self::atlas_texture(&device, (1, 1));
        let glass = (w - 2 * inset, h - 2 * inset);
        let ground = Self::atlas_texture(&device, glass);
        let front = Self::atlas_texture(&device, glass);
        let body = Self::atlas_texture(&device, (w, h));
        let bind = Self::bind(&device, &layout, &uniform, &circles, &atlas, &ground, &front, &body);
        Ok(Gpu { device, queue, surface, config, pipeline, layout, uniform, circles, room: 1, atlas, ground, front, body, glass, inset, bind })
    }

    fn circle_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some("circles"), size: (room * core::mem::size_of::<Circle>()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
    }

    /// A texture of `size` texels of G2t16, every one empty (WebGPU hands a new texture zeroed): the atlas, whose squares' gutters rest on that, and the ground, whose rows not drawn yet do.
    fn atlas_texture(device: &wgpu::Device, size: (u32, u32)) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    fn bind(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniform: &wgpu::Buffer, circles: &wgpu::Buffer, atlas: &wgpu::Texture, ground: &wgpu::Texture, front: &wgpu::Texture, body: &wgpu::Texture) -> wgpu::BindGroup {
        let view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
        let under = ground.create_view(&wgpu::TextureViewDescriptor::default());
        let over = front.create_view(&wgpu::TextureViewDescriptor::default());
        let round = body.create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("deck"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: circles.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&under) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&over) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&round) },
            ],
        })
    }

    /// The largest texture side this device makes: the page says so when a deck's atlas would pass it.
    pub fn widest(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// The canvas is now `w` by `h` pixels, the glass `inset` in: its ground, its front and its body are new ones, empty, to be drawn again at that size.
    pub fn resize(&mut self, w: u32, h: u32, inset: u32) {
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        (self.glass, self.inset) = ((w - 2 * inset, h - 2 * inset), inset);
        self.front = Self::atlas_texture(&self.device, self.glass);
        self.body = Self::atlas_texture(&self.device, (w, h));
        self.clear_ground();
    }

    /// The body whole: `px` holds every row of the canvas, G2t16.
    pub fn body(&self, px: &[u64]) {
        self.rows(&self.body, self.config.width, 0, px);
    }

    /// The ground emptied: a new texture the canvas's size, every texel α 0, so the field shows until rows land.
    pub fn clear_ground(&mut self) {
        self.ground = Self::atlas_texture(&self.device, self.glass);
        self.bind = Self::bind(&self.device, &self.layout, &self.uniform, &self.circles, &self.atlas, &self.ground, &self.front, &self.body);
    }

    /// Rows of the ground from row `y0`: `px` holds whole rows of the glass's width, G2t16 as they are.
    pub fn ground_rows(&self, y0: u32, px: &[u64]) {
        self.rows(&self.ground, self.glass.0, y0, px);
    }

    /// Rows of the front from row `y0`, likewise.
    pub fn front_rows(&self, y0: u32, px: &[u64]) {
        self.rows(&self.front, self.glass.0, y0, px);
    }

    fn rows(&self, texture: &wgpu::Texture, w: u32, y0: u32, px: &[u64]) {
        let rows = px.len() as u32 / w;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: y0, z: 0 }, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(px),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 8), rows_per_image: Some(rows) },
            wgpu::Extent3d { width: w, height: rows, depth_or_array_layers: 1 },
        );
    }

    /// A new atlas for a deck whose squares changed size or place: empty, every square to be uploaded again.
    pub fn relay(&mut self, size: (u32, u32)) {
        self.atlas = Self::atlas_texture(&self.device, size);
        self.bind = Self::bind(&self.device, &self.layout, &self.uniform, &self.circles, &self.atlas, &self.ground, &self.front, &self.body);
    }

    /// A puck's square into its place in the atlas: the u64 pixels as they are, blue's darkness in the first lane and α in the last.
    pub fn upload(&self, p: &Puck) {
        let d = p.d as u32;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.atlas, mip_level: 0, origin: wgpu::Origin3d { x: p.slot.0, y: p.slot.1, z: 0 }, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(&p.px),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(d * 8), rows_per_image: Some(d) },
            wgpu::Extent3d { width: d, height: d, depth_or_array_layers: 1 },
        );
    }

    /// One frame: the front, then `deck`'s circles as they stand (None: no circle, as on the attest screen, where the ground is the whole glass, and on a device with no deck yet), over the ground, over `field` (an opaque G2t16 pixel), at `dim` of the panel's light.
    pub fn frame(&mut self, deck: Option<&Deck>, field: u64, dim: f32) -> Result<(), String> {
        let list: Vec<Circle> = deck
            .iter()
            .flat_map(|deck| deck.order.iter().map(move |&i| (deck, i)))
            .map(|(deck, i)| {
                let p = &deck.pucks[i];
                Circle {
                    centre: [(deck.mid.0 + p.pos.0) as f32, (deck.mid.1 + p.pos.1) as f32],
                    radius: p.r as f32,
                    scale: (p.d as f64 / (p.r * 2.)) as f32,
                    origin: [p.slot.0 as f32, p.slot.1 as f32],
                    side: p.d as f32,
                    pad: 0.,
                }
            })
            .collect();
        if list.len() > self.room {
            self.room = list.len();
            self.circles = Self::circle_buffer(&self.device, self.room);
            self.bind = Self::bind(&self.device, &self.layout, &self.uniform, &self.circles, &self.atlas, &self.ground, &self.front, &self.body);
        }
        self.queue.write_buffer(&self.circles, 0, bytemuck::cast_slice(&list));
        let lane = |sh: u32| (field >> sh & 0xFFFF) as f32;
        let uniform = Uniform { field: [lane(0), lane(16), lane(32), lane(48)], count: list.len() as u32, dim, inset: self.inset as f32, pad: 0, turn: deck.map_or([1., 0.], |d| [d.turn.0 as f32, d.turn.1 as f32]), pad2: [0.; 2] };
        self.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(e) => return Err(format!("the canvas gave no frame: {e}")),
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("deck") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("deck"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        frame.present();
        Ok(())
    }
}
