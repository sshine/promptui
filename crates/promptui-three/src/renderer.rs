//! The offscreen wgpu renderer.

use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use promptui_media::Frame;
use wgpu::util::DeviceExt;

use crate::camera::Camera;
use crate::error::Error;
use crate::mesh::{Mesh, Scene, Vertex};

/// Pixel format of the frames returned by [`Three::render`].
///
/// The GPU writes sRGB-encoded RGBA bytes, which is what image and terminal
/// protocols expect for ordinary 8-bit color.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Depth format used for hidden-surface removal.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const SHADER: &str = include_str!("shader.wgsl");
const GPU_TIMEOUT: Duration = Duration::from_secs(10);
const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.015,
    g: 0.018,
    b: 0.03,
    a: 1.0,
};

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32x2];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [f32; 16],
}

struct Attachments {
    color_texture: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    readback_buffer: wgpu::Buffer,
    padded_bytes_per_row: u32,
}

/// A minimal offscreen wgpu renderer.
///
/// `Three` owns a wgpu device and queue, a color target, a depth buffer and a
/// host-readable readback buffer. Each call to [`Three::render`] draws every mesh
/// in the scene and returns a tightly packed RGBA [`Frame`].
///
/// This is intentionally much smaller than a Three.js scene graph: there are no
/// lights, materials, transforms or animations. Use [`Mesh`] builders or construct
/// meshes from vertices and indices.
///
/// # Availability
///
/// Device creation returns [`Error::NoAdapter`] when no GPU adapter is available,
/// which is common in headless CI and Nix build sandboxes. The crate always
/// compiles without a GPU; check [`Three::is_available`] or handle the error.
///
/// # Example
///
/// ```no_run
/// use promptui_three::{Camera, Mesh, Scene, Three};
///
/// # fn main() -> Result<(), promptui_three::Error> {
/// let mut three = Three::new(640, 480)?;
/// let scene = Scene::from(Mesh::cube());
/// let camera = Camera::default();
/// let frame = three.render(&scene, &camera)?;
/// assert_eq!(frame.rgba.len(), (frame.width * frame.height * 4) as usize);
/// # Ok(())
/// # }
/// ```
pub struct Three {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: wgpu::AdapterInfo,
    max_texture_dimension: u32,
    size: (u32, u32),

    pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    fallback_bind_group: wgpu::BindGroup,

    color_texture: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    readback_buffer: wgpu::Buffer,
    padded_bytes_per_row: u32,
}

impl Three {
    /// Creates an offscreen renderer with the given framebuffer size.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidSize`] for a zero or oversized framebuffer,
    /// [`Error::NoBackend`] if this build has no usable wgpu backend,
    /// [`Error::NoAdapter`] if no GPU adapter is available, or
    /// [`Error::Device`] if device creation fails.
    pub fn new(width: u32, height: u32) -> Result<Self, Error> {
        if width == 0 || height == 0 {
            return Err(Error::InvalidSize {
                width,
                height,
                reason: "width and height must be non-zero".to_owned(),
            });
        }

        let instance = Self::create_instance()?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|error| Error::NoAdapter(error.to_string()))?;

        let adapter_info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("promptui-three device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults(),
            ..Default::default()
        }))
        .map_err(|error| Error::Device(error.to_string()))?;

        let max_texture_dimension = device.limits().max_texture_dimension_2d;
        Self::validate_size(width, height, max_texture_dimension)?;

        let (shader, camera_uniform_layout, texture_layout) = Self::create_pipeline_layout(&device);
        let pipeline =
            Self::create_pipeline(&device, &shader, &camera_uniform_layout, &texture_layout);

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("promptui-three camera uniform"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("promptui-three camera bind group"),
            layout: &camera_uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &camera_buffer,
                    offset: 0,
                    size: None,
                }),
            }],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("promptui-three sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let fallback_bind_group =
            Self::create_white_bind_group(&device, &queue, &texture_layout, &sampler);
        let attachments = Self::create_attachments(&device, width, height);

        Ok(Self {
            device,
            queue,
            adapter_info,
            max_texture_dimension,
            size: (width, height),
            pipeline,
            camera_buffer,
            camera_bind_group,
            texture_bind_group_layout: texture_layout,
            sampler,
            fallback_bind_group,
            color_texture: attachments.color_texture,
            color_view: attachments.color_view,
            depth_texture: attachments.depth_texture,
            depth_view: attachments.depth_view,
            readback_buffer: attachments.readback_buffer,
            padded_bytes_per_row: attachments.padded_bytes_per_row,
        })
    }

    /// Returns `true` when a wgpu adapter can be obtained on this machine.
    ///
    /// This is a cheap availability probe for callers that want to fall back to a
    /// static image in headless environments. It does not create a renderer.
    #[must_use]
    pub fn is_available() -> bool {
        let Ok(instance) = Self::create_instance() else {
            return false;
        };
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .is_ok()
    }

    /// Returns information about the adapter backing this renderer.
    #[must_use]
    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// Returns the current framebuffer size in pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Returns the current framebuffer width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.size.0
    }

    /// Returns the current framebuffer height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.size.1
    }

    /// Resizes the offscreen framebuffer.
    ///
    /// The next [`Three::render`] call uses the new aspect ratio automatically.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidSize`] for a zero or oversized framebuffer.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        Self::validate_size(width, height, self.max_texture_dimension)?;

        if self.size == (width, height) {
            return Ok(());
        }

        let attachments = Self::create_attachments(&self.device, width, height);
        self.color_texture = attachments.color_texture;
        self.color_view = attachments.color_view;
        self.depth_texture = attachments.depth_texture;
        self.depth_view = attachments.depth_view;
        self.readback_buffer = attachments.readback_buffer;
        self.padded_bytes_per_row = attachments.padded_bytes_per_row;
        self.size = (width, height);
        Ok(())
    }

    /// Renders a scene from a camera into a tightly packed RGBA frame.
    ///
    /// The camera aspect ratio is derived from the current framebuffer size. The
    /// scene and camera are validated before any GPU commands are recorded.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidMesh`], [`Error::InvalidTexture`] or
    /// [`Error::InvalidCamera`] for invalid input, and [`Error::Poll`] or
    /// [`Error::Readback`] if the GPU does not produce a frame in time.
    pub fn render(&mut self, scene: &Scene, camera: &Camera) -> Result<Frame, Error> {
        scene.validate()?;
        camera.validate()?;

        for mesh in &scene.meshes {
            if let Some(texture) = &mesh.texture
                && (texture.width > self.max_texture_dimension
                    || texture.height > self.max_texture_dimension)
            {
                return Err(Error::InvalidTexture(format!(
                    "{}x{} texture exceeds the adapter limit of {}",
                    texture.width, texture.height, self.max_texture_dimension
                )));
            }
        }

        let (width, height) = self.size;
        let aspect = width as f32 / height as f32;
        let view_projection = camera.view_projection(aspect);
        let uniform = CameraUniform {
            view_proj: view_projection.to_cols_array(),
        };
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("promptui-three encoder"),
            });

        {
            let color_attachment = Some(wgpu::RenderPassColorAttachment {
                view: &self.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                    store: wgpu::StoreOp::Store,
                },
            });
            let depth_attachment = wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            };

            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("promptui-three render pass"),
                color_attachments: &[color_attachment],
                depth_stencil_attachment: Some(depth_attachment),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);

            for mesh in &scene.meshes {
                let vertex_buffer =
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("promptui-three vertices"),
                            contents: bytemuck::cast_slice(&mesh.vertices),
                            usage: wgpu::BufferUsages::VERTEX,
                        });
                let index_buffer =
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("promptui-three indices"),
                            contents: bytemuck::cast_slice(&mesh.indices),
                            usage: wgpu::BufferUsages::INDEX,
                        });
                let bind_group = self.mesh_bind_group(mesh);

                pass.set_bind_group(1, &bind_group, &[]);
                pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
            }
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        let _ = self.queue.submit(Some(encoder.finish()));
        self.wait_for_gpu()?;
        self.read_frame()
    }

    fn create_instance() -> Result<wgpu::Instance, Error> {
        if wgpu::Instance::enabled_backend_features().is_empty() {
            return Err(Error::NoBackend);
        }
        Ok(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ))
    }

    fn validate_size(width: u32, height: u32, max_texture_dimension: u32) -> Result<(), Error> {
        if width == 0 || height == 0 {
            return Err(Error::InvalidSize {
                width,
                height,
                reason: "width and height must be non-zero".to_owned(),
            });
        }

        if width > max_texture_dimension || height > max_texture_dimension {
            return Err(Error::InvalidSize {
                width,
                height,
                reason: format!(
                    "exceeds the adapter limit of {max_texture_dimension} pixels per dimension"
                ),
            });
        }

        Ok(())
    }

    fn create_pipeline_layout(
        device: &wgpu::Device,
    ) -> (
        wgpu::ShaderModule,
        wgpu::BindGroupLayout,
        wgpu::BindGroupLayout,
    ) {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("promptui-three shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("promptui-three camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("promptui-three texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        (shader, camera_layout, texture_layout)
    }

    fn create_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        camera_layout: &wgpu::BindGroupLayout,
        texture_layout: &wgpu::BindGroupLayout,
    ) -> wgpu::RenderPipeline {
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("promptui-three pipeline layout"),
            bind_group_layouts: &[Some(camera_layout), Some(texture_layout)],
            immediate_size: 0,
        });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        };
        let vertex_buffers = [Some(vertex_layout)];
        let color_targets = [Some(wgpu::ColorTargetState {
            format: COLOR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("promptui-three pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &vertex_buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    fn create_white_bind_group(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        let extent = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("promptui-three white texture"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            extent,
        );

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("promptui-three white bind group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn mesh_bind_group(&self, mesh: &Mesh) -> wgpu::BindGroup {
        let Some(texture) = &mesh.texture else {
            return self.fallback_bind_group.clone();
        };

        let extent = wgpu::Extent3d {
            width: texture.width,
            height: texture.height,
            depth_or_array_layers: 1,
        };
        let gpu_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("promptui-three mesh texture"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &texture.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(texture.width * 4),
                rows_per_image: Some(texture.height),
            },
            extent,
        );

        let view = gpu_texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("promptui-three mesh bind group"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    fn create_attachments(device: &wgpu::Device, width: u32, height: u32) -> Attachments {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let color_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("promptui-three color target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("promptui-three depth target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let unpadded_bytes_per_row = width * 4;
        let padded_bytes_per_row = unpadded_bytes_per_row
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("promptui-three readback"),
            size: u64::from(padded_bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Attachments {
            color_texture,
            color_view,
            depth_texture,
            depth_view,
            readback_buffer,
            padded_bytes_per_row,
        }
    }

    fn wait_for_gpu(&self) -> Result<(), Error> {
        let poll_type = wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(GPU_TIMEOUT),
        };
        self.device
            .poll(poll_type)
            .map(|_| ())
            .map_err(|error| Error::Poll(error.to_string()))
    }

    fn read_frame(&self) -> Result<Frame, Error> {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.readback_buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.wait_for_gpu()?;

        match receiver.recv_timeout(GPU_TIMEOUT) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(Error::Readback(error.to_string())),
            Err(error) => {
                return Err(Error::Readback(format!(
                    "mapping callback did not run: {error}"
                )));
            }
        }

        let (width, height) = self.size;
        let unpadded_bytes_per_row = width as usize * 4;
        let padded_bytes_per_row = self.padded_bytes_per_row as usize;

        let mapped = match self.readback_buffer.slice(..).get_mapped_range() {
            Ok(mapped) => mapped,
            Err(error) => {
                self.readback_buffer.unmap();
                return Err(Error::Readback(error.to_string()));
            }
        };

        let mut rgba = Vec::with_capacity(unpadded_bytes_per_row * height as usize);
        for row in mapped.chunks(padded_bytes_per_row) {
            let bytes = row.len().min(unpadded_bytes_per_row);
            rgba.extend_from_slice(&row[..bytes]);
        }
        drop(mapped);
        self.readback_buffer.unmap();

        let expected = unpadded_bytes_per_row * height as usize;
        if rgba.len() != expected {
            return Err(Error::Readback(format!(
                "expected {expected} tightly packed bytes, got {}",
                rgba.len()
            )));
        }

        Ok(Frame {
            width,
            height,
            rgba,
        })
    }
}

/// Alias for [`Three`].
pub type Renderer = Three;

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::Three;
    use crate::camera::Camera;
    use crate::mesh::{Mesh, Scene, Texture, Vertex};
    use promptui_media::Frame;

    fn renderer(width: u32, height: u32) -> Option<Three> {
        match Three::new(width, height) {
            Ok(three) => Some(three),
            Err(error) => {
                eprintln!("skipping GPU test: {error}");
                None
            }
        }
    }

    fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * frame.width + x) * 4) as usize;
        [
            frame.rgba[offset],
            frame.rgba[offset + 1],
            frame.rgba[offset + 2],
            frame.rgba[offset + 3],
        ]
    }

    fn unique_colors(frame: &Frame) -> usize {
        frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .collect::<HashSet<_>>()
            .len()
    }

    fn quad(color: [f32; 4], z: f32) -> Mesh {
        Mesh {
            vertices: vec![
                Vertex::new([-0.9, -0.9, z], color),
                Vertex::new([0.9, -0.9, z], color),
                Vertex::new([0.9, 0.9, z], color),
                Vertex::new([-0.9, 0.9, z], color),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            texture: None,
        }
    }

    fn render(three: &mut Three, scene: &Scene, camera: &Camera) -> Frame {
        match three.render(scene, camera) {
            Ok(frame) => frame,
            Err(error) => panic!("GPU render failed after a renderer was created: {error}"),
        }
    }

    #[test]
    fn zero_sized_renderer_is_rejected_without_a_gpu() {
        assert!(matches!(
            Three::new(0, 10),
            Err(crate::error::Error::InvalidSize { .. })
        ));
        assert!(matches!(
            Three::new(10, 0),
            Err(crate::error::Error::InvalidSize { .. })
        ));
    }

    #[test]
    fn renders_a_colored_triangle() {
        let Some(mut three) = renderer(64, 48) else {
            return;
        };
        let scene = Scene::triangle();
        let frame = render(&mut three, &scene, &Camera::default());

        assert_eq!(frame.width, 64);
        assert_eq!(frame.height, 48);
        assert_eq!(frame.rgba.len(), 64 * 48 * 4);

        let corner = pixel(&frame, 0, 0);
        let centre = pixel(&frame, 32, 24);
        assert_ne!(corner, centre, "the triangle should cover the centre pixel");
        assert!(unique_colors(&frame) > 8, "expected interpolated colors");

        let has_red = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[0] > 200 && pixel[1] < 140 && pixel[2] < 140);
        let has_green = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[1] > 200 && pixel[0] < 140 && pixel[2] < 140);
        let has_blue = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[2] > 200 && pixel[0] < 140 && pixel[1] < 140);
        assert!(has_red && has_green && has_blue);
        assert_eq!(centre[3], 255);
    }

    #[test]
    fn depth_test_keeps_the_near_mesh_in_front() {
        let Some(mut three) = renderer(64, 64) else {
            return;
        };

        let mut scene = Scene::new();
        // The near, red quad is drawn first. Without depth testing the far,
        // green quad drawn afterwards would overwrite it.
        scene.push(quad([1.0, 0.0, 0.0, 1.0], 0.0));
        scene.push(quad([0.0, 1.0, 0.0, 1.0], -1.0));

        let frame = render(&mut three, &scene, &Camera::default());
        let centre = pixel(&frame, 32, 32);
        assert!(
            centre[0] > 200 && centre[1] < 80 && centre[2] < 80,
            "expected the near red quad at the centre, got {centre:?}"
        );
    }

    #[test]
    fn renders_a_textured_mesh() {
        let Some(mut three) = renderer(64, 64) else {
            return;
        };

        let texture = match Texture::new(
            2,
            1,
            vec![
                255, 0, 0, 255, // left texel: red
                0, 0, 255, 255, // right texel: blue
            ],
        ) {
            Ok(texture) => texture,
            Err(error) => panic!("expected a valid texture: {error}"),
        };

        let mesh = Mesh {
            vertices: vec![
                Vertex::with_uv([-1.0, -1.0, 0.0], [1.0, 1.0, 1.0, 1.0], [0.0, 1.0]),
                Vertex::with_uv([1.0, -1.0, 0.0], [1.0, 1.0, 1.0, 1.0], [1.0, 1.0]),
                Vertex::with_uv([1.0, 1.0, 0.0], [1.0, 1.0, 1.0, 1.0], [1.0, 0.0]),
                Vertex::with_uv([-1.0, 1.0, 0.0], [1.0, 1.0, 1.0, 1.0], [0.0, 0.0]),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            texture: Some(texture),
        };
        let scene = Scene::from_mesh(mesh);
        let frame = render(&mut three, &scene, &Camera::default());

        let left = pixel(&frame, 16, 32);
        let right = pixel(&frame, 48, 32);
        assert!(
            left[0] > 200 && left[2] < 80,
            "expected red on the left, got {left:?}"
        );
        assert!(
            right[2] > 200 && right[0] < 80,
            "expected blue on the right, got {right:?}"
        );
    }

    #[test]
    fn renders_a_cube_and_resizes() {
        let Some(mut three) = renderer(32, 32) else {
            return;
        };
        let scene = Scene::cube();
        let camera = match Camera::perspective(
            [3.0, 2.0, 4.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            45.0,
            0.1,
            100.0,
        ) {
            Ok(camera) => camera,
            Err(error) => panic!("expected a valid camera: {error}"),
        };

        let frame = render(&mut three, &scene, &camera);
        assert_eq!(three.size(), (32, 32));
        assert_eq!(frame.width, 32);
        assert_eq!(frame.height, 32);
        assert_eq!(frame.rgba.len(), 32 * 32 * 4);
        assert!(
            unique_colors(&frame) > 3,
            "expected several cube face colors"
        );

        match three.resize(48, 24) {
            Ok(()) => {}
            Err(error) => panic!("resize failed: {error}"),
        }
        assert_eq!(three.size(), (48, 24));

        let frame = render(&mut three, &scene, &camera);
        assert_eq!(frame.width, 48);
        assert_eq!(frame.height, 24);
        assert_eq!(frame.rgba.len(), 48 * 24 * 4);
        assert!(unique_colors(&frame) > 3);
    }

    #[test]
    fn empty_scene_renders_the_clear_color() {
        let Some(mut three) = renderer(16, 16) else {
            return;
        };
        let frame = render(&mut three, &Scene::new(), &Camera::default());
        assert_eq!(frame.rgba.len(), 16 * 16 * 4);
        assert_eq!(unique_colors(&frame), 1);
        assert_eq!(pixel(&frame, 0, 0)[3], 255);
    }
}
