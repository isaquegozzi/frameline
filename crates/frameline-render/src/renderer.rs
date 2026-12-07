use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::Path;
use std::sync::mpsc;
use std::time::SystemTime;

use frameline_core::{
    BackgroundStyle, CameraFrameSample, CanvasStyle, CursorConfig, MotionBlurConfig,
    SmoothedCursorSample,
};
use glam::Vec2;
use thiserror::Error;
use tracing::{debug, warn};

use crate::hud_overlay::{HUD_TEX_BYTES, HUD_TEX_HEIGHT, HUD_TEX_WIDTH, rasterize_keystroke_pill};
use crate::uniforms::StudioUniforms;

const SHADER_SOURCE: &str = include_str!("shaders/studio_composite.wgsl");

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("invalid render dimensions: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("source RGBA buffer length mismatch: expected {expected} bytes, got {actual}")]
    InvalidBufferSize { expected: usize, actual: usize },
    #[error("no compatible GPU or software fallback adapter found: {0}")]
    NoAdapter(String),
    #[error("failed to create GPU logical device: {0}")]
    DeviceRequest(String),
    #[error("failed while polling GPU device: {0}")]
    DevicePoll(String),
    #[error("failed to map GPU readback staging buffer: {0}")]
    ReadbackMap(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("PNG encoding error: {0}")]
    PngEncode(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuAdapterInfo {
    pub name: String,
    pub backend: String,
    pub device_type: String,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameRenderInput<'a> {
    pub src_rgba: &'a [u8],
    pub src_width: u32,
    pub src_height: u32,
    pub camera: CameraFrameSample,
    pub cursor: SmoothedCursorSample,
    pub canvas: &'a CanvasStyle,
    pub motion_blur: &'a MotionBlurConfig,
    pub cursor_config: &'a CursorConfig,
    pub is_export: bool,
}

/// Computes `[x0, y0, width, height]` in output pixel coordinates centered inside the padded canvas
/// (`pad_px = min(output_w, output_h) * padding.clamp(0.0, 0.25)`), fitting cleanly inside
/// `(output_w - 2*pad_px, output_h - 2*pad_px)`.
///
/// For vertical (`9:16`) or square (`1:1`) canvases, the inner frame fills the entire padded
/// canvas box `(output_w - 2*pad_px, output_h - 2*pad_px)` cleanly so cover-crop panning via
/// `CameraState::view_w / view_h` uses the full studio canvas.
pub fn compute_inner_frame_rect(
    output_w: u32,
    output_h: u32,
    src_w: u32,
    src_h: u32,
    padding: f32,
) -> [f32; 4] {
    let out_size = Vec2::new(output_w.max(1) as f32, output_h.max(1) as f32);
    let pad_frac = if padding.is_finite() {
        padding.clamp(0.0, 0.25)
    } else {
        0.0
    };
    let pad_px = out_size.min_element() * pad_frac;
    let avail = (out_size - Vec2::splat(2.0 * pad_px)).max(Vec2::ONE);

    let out_ar = out_size.x / out_size.y;
    let src_ar = if src_w > 0 && src_h > 0 {
        src_w as f32 / src_h as f32
    } else {
        out_ar
    };

    // Vertical (9:16) and square (1:1) canvases fill the padded canvas box; aspect cover-crop is
    // handled cleanly by `CameraState::view_w / view_h`.
    if out_ar <= 1.05 {
        return [pad_px, pad_px, avail.x, avail.y];
    }

    // Landscape canvases fit the source aspect cleanly inside the padded bounds so unzoomed
    // recordings never lose top/bottom edges or suffer distortion.
    let avail_ar = avail.x / avail.y;
    let frame_size = if avail_ar > src_ar {
        Vec2::new((avail.y * src_ar).min(avail.x), avail.y)
    } else {
        Vec2::new(avail.x, (avail.x / src_ar).min(avail.y))
    };

    let origin = (out_size - frame_size) * 0.5;
    [origin.x, origin.y, frame_size.x, frame_size.y]
}

fn padded_bytes_per_row(width: u32) -> Result<u32, RenderError> {
    let unpadded = width
        .checked_mul(4)
        .ok_or(RenderError::InvalidDimensions { width, height: 1 })?;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    unpadded
        .checked_add(align - 1)
        .map(|v| (v / align) * align)
        .ok_or(RenderError::InvalidDimensions { width, height: 1 })
}

fn create_rgba_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_linear_sampler(device: &wgpu::Device, label: &str) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    })
}

fn upload_rgba_texture(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    rgba: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

fn load_png_rgba(path: &str, max_dim: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let file = File::open(path).map_err(|e| format!("open failed: {e}"))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("invalid PNG header: {e}"))?;

    let (width, height) = {
        let info = reader.info();
        (info.width, info.height)
    };
    if width == 0 || height == 0 || width > max_dim || height > max_dim {
        return Err(format!(
            "unsupported PNG dimensions {width}x{height} (max {max_dim})"
        ));
    }

    let out_size = reader.output_buffer_size();
    let mut raw = vec![0_u8; out_size];
    let frame_info = reader
        .next_frame(&mut raw)
        .map_err(|e| format!("PNG decode failed: {e}"))?;
    let bytes = &raw[..frame_info.buffer_size()];
    let pixel_count = (frame_info.width as usize)
        .checked_mul(frame_info.height as usize)
        .ok_or_else(|| "PNG pixel count overflow".to_owned())?;

    let rgba = match frame_info.color_type {
        png::ColorType::Rgba => {
            let needed = pixel_count
                .checked_mul(4)
                .ok_or_else(|| "RGBA buffer size overflow".to_owned())?;
            if bytes.len() < needed {
                return Err("truncated RGBA PNG frame".to_owned());
            }
            bytes[..needed].to_vec()
        }
        png::ColorType::Rgb => {
            let needed = pixel_count
                .checked_mul(3)
                .ok_or_else(|| "RGB buffer size overflow".to_owned())?;
            if bytes.len() < needed {
                return Err("truncated RGB PNG frame".to_owned());
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &[r, g, b] in bytes[..needed].as_chunks::<3>().0 {
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            if bytes.len() < pixel_count {
                return Err("truncated Grayscale PNG frame".to_owned());
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in &bytes[..pixel_count] {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let needed = pixel_count
                .checked_mul(2)
                .ok_or_else(|| "GrayscaleAlpha buffer size overflow".to_owned())?;
            if bytes.len() < needed {
                return Err("truncated GrayscaleAlpha PNG frame".to_owned());
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &[g, a] in bytes[..needed].as_chunks::<2>().0 {
                out.extend_from_slice(&[g, g, g, a]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err("unexpected Indexed PNG format after EXPAND".to_owned());
        }
    };

    Ok((frame_info.width, frame_info.height, rgba))
}

fn create_target_and_readback(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> Result<(wgpu::Texture, wgpu::TextureView, wgpu::Buffer, u32), RenderError> {
    let bytes_per_row = padded_bytes_per_row(width)?;
    let readback_size = u64::from(bytes_per_row)
        .checked_mul(u64::from(height))
        .ok_or(RenderError::InvalidDimensions { width, height })?;

    let target_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("frameline-target-texture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target_view = target_texture.create_view(&wgpu::TextureViewDescriptor::default());

    let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("frameline-readback-buffer"),
        size: readback_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    Ok((target_texture, target_view, readback_buffer, bytes_per_row))
}

#[allow(clippy::too_many_arguments)]
fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    src_view: &wgpu::TextureView,
    src_sampler: &wgpu::Sampler,
    wallpaper_view: &wgpu::TextureView,
    wallpaper_sampler: &wgpu::Sampler,
    hud_view: &wgpu::TextureView,
    hud_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("frameline-studio-bind-group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(src_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(src_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(wallpaper_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(wallpaper_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(hud_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(hud_sampler),
            },
        ],
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WallpaperCache {
    path: String,
    modified: Option<SystemTime>,
    dims: Option<(u32, u32)>,
}

/// Reusable single-pipeline `wgpu` studio compositor for headless export and preview rendering.
pub struct StudioRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: GpuAdapterInfo,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    wallpaper_sampler: wgpu::Sampler,
    hud_sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    src_texture: wgpu::Texture,
    src_view: wgpu::TextureView,
    wallpaper_texture: wgpu::Texture,
    wallpaper_view: wgpu::TextureView,
    wallpaper_width: u32,
    wallpaper_height: u32,
    wallpaper_cache: Option<WallpaperCache>,
    wallpaper_load_count: u64,
    hud_texture: wgpu::Texture,
    hud_view: wgpu::TextureView,
    hud_rgba: Vec<u8>,
    hud_label: Option<String>,
    hud_enabled: bool,
    hud_upload_count: u64,
    bind_group: wgpu::BindGroup,
    target_texture: wgpu::Texture,
    target_view: wgpu::TextureView,
    readback_buffer: wgpu::Buffer,
    padded_bytes_per_row: u32,
    output_width: u32,
    output_height: u32,
    src_width: u32,
    src_height: u32,
    has_uploaded_source: bool,
}

impl StudioRenderer {
    pub fn new_headless(
        output_width: u32,
        output_height: u32,
        src_width: u32,
        src_height: u32,
    ) -> Result<Self, RenderError> {
        if output_width == 0 || output_height == 0 {
            return Err(RenderError::InvalidDimensions {
                width: output_width,
                height: output_height,
            });
        }
        if src_width == 0 || src_height == 0 {
            return Err(RenderError::InvalidDimensions {
                width: src_width,
                height: src_height,
            });
        }

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = match pollster::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            },
        )) {
            Ok(adapter) => adapter,
            Err(hw_err) => {
                debug!("Hardware GPU adapter unavailable ({hw_err}), trying fallback adapter");
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: true,
                }))
                .map_err(|fb_err| {
                    RenderError::NoAdapter(format!("hardware: {hw_err}; fallback: {fb_err}"))
                })?
            }
        };

        let raw_info = adapter.get_info();
        let adapter_info = GpuAdapterInfo {
            name: raw_info.name,
            backend: format!("{:?}", raw_info.backend),
            device_type: format!("{:?}", raw_info.device_type),
        };

        let required_limits =
            wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("frameline-studio-device"),
            required_features: wgpu::Features::empty(),
            required_limits,
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| RenderError::DeviceRequest(e.to_string()))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frameline-studio-composite-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER_SOURCE.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frameline-studio-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<StudioUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frameline-studio-pipeline-layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("frameline-studio-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let sampler = create_linear_sampler(&device, "frameline-src-sampler");
        let wallpaper_sampler = create_linear_sampler(&device, "frameline-wallpaper-sampler");
        let hud_sampler = create_linear_sampler(&device, "frameline-hud-sampler");

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frameline-studio-uniforms"),
            size: std::mem::size_of::<StudioUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (src_texture, src_view) =
            create_rgba_texture(&device, "frameline-src-texture", src_width, src_height);

        // Default 1x1 transparent dummy wallpaper texture when Gradient or Solid backdrop is used.
        let (wallpaper_texture, wallpaper_view) =
            create_rgba_texture(&device, "frameline-wallpaper-texture", 1, 1);
        upload_rgba_texture(&queue, &wallpaper_texture, 1, 1, &[0, 0, 0, 0]);

        // Reusable 512x80 RGBA overlay texture for the minimal keystroke pill HUD.
        let (hud_texture, hud_view) = create_rgba_texture(
            &device,
            "frameline-hud-texture",
            HUD_TEX_WIDTH,
            HUD_TEX_HEIGHT,
        );
        let hud_rgba = vec![0_u8; HUD_TEX_BYTES];
        upload_rgba_texture(
            &queue,
            &hud_texture,
            HUD_TEX_WIDTH,
            HUD_TEX_HEIGHT,
            &hud_rgba,
        );

        let bind_group = create_bind_group(
            &device,
            &bind_group_layout,
            &uniform_buffer,
            &src_view,
            &sampler,
            &wallpaper_view,
            &wallpaper_sampler,
            &hud_view,
            &hud_sampler,
        );
        let (target_texture, target_view, readback_buffer, padded_bytes_per_row) =
            create_target_and_readback(&device, output_width, output_height)?;

        Ok(Self {
            device,
            queue,
            adapter_info,
            pipeline,
            bind_group_layout,
            sampler,
            wallpaper_sampler,
            hud_sampler,
            uniform_buffer,
            src_texture,
            src_view,
            wallpaper_texture,
            wallpaper_view,
            wallpaper_width: 1,
            wallpaper_height: 1,
            wallpaper_cache: None,
            wallpaper_load_count: 0,
            hud_texture,
            hud_view,
            hud_rgba,
            hud_label: None,
            hud_enabled: false,
            hud_upload_count: 0,
            bind_group,
            target_texture,
            target_view,
            readback_buffer,
            padded_bytes_per_row,
            output_width,
            output_height,
            src_width,
            src_height,
            has_uploaded_source: false,
        })
    }

    pub fn adapter_info(&self) -> GpuAdapterInfo {
        self.adapter_info.clone()
    }

    /// Returns the current output render target dimensions `(width, height)` in pixels.
    pub fn output_dimensions(&self) -> (u32, u32) {
        (self.output_width, self.output_height)
    }

    /// Returns the current source frame texture dimensions `(width, height)` in pixels.
    pub fn source_dimensions(&self) -> (u32, u32) {
        (self.src_width, self.src_height)
    }

    /// Updates the optional bottom-center monochrome keystroke HUD pill label (e.g. `"Ctrl + K"`).
    ///
    /// Rasterization and GPU texture upload only run when the trimmed label actually changes.
    /// Pass `None` (or empty/whitespace) to hide the keystroke pill cleanly.
    pub fn set_keystroke_overlay(&mut self, label: Option<&str>) {
        let normalized = label.map(str::trim).filter(|s| !s.is_empty());
        if self.hud_label.as_deref() == normalized {
            return;
        }

        match normalized {
            Some(text) if rasterize_keystroke_pill(text, &mut self.hud_rgba) => {
                upload_rgba_texture(
                    &self.queue,
                    &self.hud_texture,
                    HUD_TEX_WIDTH,
                    HUD_TEX_HEIGHT,
                    &self.hud_rgba,
                );
                self.hud_label = Some(text.to_owned());
                self.hud_enabled = true;
                self.hud_upload_count += 1;
            }
            _ => {
                self.hud_label = None;
                self.hud_enabled = false;
            }
        }
    }

    /// Returns the currently active keystroke overlay label, if any.
    pub fn keystroke_overlay(&self) -> Option<&str> {
        self.hud_label.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn wallpaper_load_count(&self) -> u64 {
        self.wallpaper_load_count
    }

    #[cfg(test)]
    pub(crate) fn hud_upload_count(&self) -> u64 {
        self.hud_upload_count
    }

    fn rebuild_bind_group(&mut self) {
        self.bind_group = create_bind_group(
            &self.device,
            &self.bind_group_layout,
            &self.uniform_buffer,
            &self.src_view,
            &self.sampler,
            &self.wallpaper_view,
            &self.wallpaper_sampler,
            &self.hud_view,
            &self.hud_sampler,
        );
    }

    fn ensure_wallpaper(&mut self, path: &str) -> Option<(u32, u32)> {
        let trimmed = path.trim();
        let modified = if trimmed.is_empty() {
            None
        } else {
            fs::metadata(trimmed).and_then(|m| m.modified()).ok()
        };

        if let Some(cache) = &self.wallpaper_cache
            && cache.path == trimmed
            && cache.modified == modified
        {
            return cache.dims;
        }

        if trimmed.is_empty() {
            warn!("wallpaper path is empty; falling back to ObsidianMist gradient");
            self.wallpaper_cache = Some(WallpaperCache {
                path: String::new(),
                modified: None,
                dims: None,
            });
            return None;
        }

        let max_dim = self.device.limits().max_texture_dimension_2d;
        match load_png_rgba(trimmed, max_dim) {
            Ok((width, height, rgba)) => {
                if width != self.wallpaper_width || height != self.wallpaper_height {
                    let (tex, view) = create_rgba_texture(
                        &self.device,
                        "frameline-wallpaper-texture",
                        width,
                        height,
                    );
                    self.wallpaper_texture = tex;
                    self.wallpaper_view = view;
                    self.wallpaper_width = width;
                    self.wallpaper_height = height;
                    self.rebuild_bind_group();
                }

                upload_rgba_texture(&self.queue, &self.wallpaper_texture, width, height, &rgba);
                self.wallpaper_load_count += 1;
                self.wallpaper_cache = Some(WallpaperCache {
                    path: trimmed.to_owned(),
                    modified,
                    dims: Some((width, height)),
                });
                Some((width, height))
            }
            Err(err) => {
                warn!(
                    path = %trimmed,
                    error = %err,
                    "failed to load PNG wallpaper; falling back to ObsidianMist gradient"
                );
                self.wallpaper_cache = Some(WallpaperCache {
                    path: trimmed.to_owned(),
                    modified,
                    dims: None,
                });
                None
            }
        }
    }

    /// Resizes output and/or source GPU textures and readback staging buffer.
    /// No-op with zero reallocation when all dimensions match current allocations.
    pub fn resize(
        &mut self,
        output_width: u32,
        output_height: u32,
        src_width: u32,
        src_height: u32,
    ) -> Result<(), RenderError> {
        if output_width == 0 || output_height == 0 {
            return Err(RenderError::InvalidDimensions {
                width: output_width,
                height: output_height,
            });
        }
        if src_width == 0 || src_height == 0 {
            return Err(RenderError::InvalidDimensions {
                width: src_width,
                height: src_height,
            });
        }

        if output_width == self.output_width
            && output_height == self.output_height
            && src_width == self.src_width
            && src_height == self.src_height
        {
            return Ok(());
        }

        if src_width != self.src_width || src_height != self.src_height {
            let (src_texture, src_view) = create_rgba_texture(
                &self.device,
                "frameline-src-texture",
                src_width,
                src_height,
            );
            self.src_texture = src_texture;
            self.src_view = src_view;
            self.src_width = src_width;
            self.src_height = src_height;
            self.has_uploaded_source = false;
            self.rebuild_bind_group();
        }

        if output_width != self.output_width || output_height != self.output_height {
            let (target_texture, target_view, readback_buffer, padded_bytes_per_row) =
                create_target_and_readback(&self.device, output_width, output_height)?;
            self.target_texture = target_texture;
            self.target_view = target_view;
            self.readback_buffer = readback_buffer;
            self.padded_bytes_per_row = padded_bytes_per_row;
            self.output_width = output_width;
            self.output_height = output_height;
        }

        Ok(())
    }

    pub fn render_frame_into(
        &mut self,
        input: &FrameRenderInput<'_>,
        out_rgba: &mut Vec<u8>,
    ) -> Result<(), RenderError> {
        self.render_frame_into_inner(input, true, out_rgba)
    }

    fn render_frame_into_inner(
        &mut self,
        input: &FrameRenderInput<'_>,
        upload_source: bool,
        out_rgba: &mut Vec<u8>,
    ) -> Result<(), RenderError> {
        if input.src_width == 0 || input.src_height == 0 {
            return Err(RenderError::InvalidDimensions {
                width: input.src_width,
                height: input.src_height,
            });
        }

        if input.src_width != self.src_width || input.src_height != self.src_height {
            self.resize(
                self.output_width,
                self.output_height,
                input.src_width,
                input.src_height,
            )?;
        }

        let must_upload = upload_source || !self.has_uploaded_source;
        if must_upload {
            let expected_src_bytes = (input.src_width as usize)
                .checked_mul(input.src_height as usize)
                .and_then(|px| px.checked_mul(4))
                .ok_or(RenderError::InvalidDimensions {
                    width: input.src_width,
                    height: input.src_height,
                })?;
            if input.src_rgba.len() != expected_src_bytes {
                return Err(RenderError::InvalidBufferSize {
                    expected: expected_src_bytes,
                    actual: input.src_rgba.len(),
                });
            }

            upload_rgba_texture(
                &self.queue,
                &self.src_texture,
                input.src_width,
                input.src_height,
                input.src_rgba,
            );
            self.has_uploaded_source = true;
        }

        let wallpaper_dims = match &input.canvas.background {
            BackgroundStyle::Wallpaper { path, .. } => self.ensure_wallpaper(path),
            BackgroundStyle::Gradient { .. } | BackgroundStyle::Solid { .. } => None,
        };

        let uniforms = StudioUniforms::from_input(
            self.output_width,
            self.output_height,
            input,
            wallpaper_dims,
            self.hud_enabled,
        );
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frameline-studio-encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("frameline-studio-composite-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_bytes_per_row),
                    rows_per_image: Some(self.output_height),
                },
            },
            wgpu::Extent3d {
                width: self.output_width,
                height: self.output_height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = self.readback_buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });

        self.device
            .poll(wgpu::PollType::Wait)
            .map_err(|e| RenderError::DevicePoll(e.to_string()))?;

        let map_res = rx
            .recv()
            .map_err(|_| RenderError::ReadbackMap("GPU readback channel disconnected".into()))?;
        map_res.map_err(|e| RenderError::ReadbackMap(e.to_string()))?;

        let mapped = slice.get_mapped_range();
        let unpadded = (self.output_width as usize) * 4;
        let padded = self.padded_bytes_per_row as usize;
        let total_bytes = unpadded * (self.output_height as usize);

        out_rgba.clear();
        if out_rgba.capacity() < total_bytes {
            out_rgba.reserve(total_bytes - out_rgba.len());
        }

        if padded == unpadded {
            out_rgba.extend_from_slice(&mapped[..total_bytes]);
        } else {
            for row in 0..(self.output_height as usize) {
                let start = row * padded;
                out_rgba.extend_from_slice(&mapped[start..start + unpadded]);
            }
        }

        drop(mapped);
        self.readback_buffer.unmap();
        Ok(())
    }

    pub fn render_frame(&mut self, input: &FrameRenderInput<'_>) -> Result<Vec<u8>, RenderError> {
        let mut out = Vec::with_capacity(
            (self.output_width as usize) * (self.output_height as usize) * 4,
        );
        self.render_frame_into(input, &mut out)?;
        Ok(out)
    }

    /// Renders a real-time preview frame into a caller-owned reusable RGBA8 buffer (forcing preview
    /// motion-blur sample budget) and returns `(output_width, output_height)`.
    pub fn render_preview_rgba(
        &mut self,
        input: &FrameRenderInput<'_>,
        out_rgba: &mut Vec<u8>,
    ) -> Result<(u32, u32), RenderError> {
        self.render_preview_rgba_with_upload(input, true, out_rgba)
    }

    /// Renders a real-time preview frame while optionally reusing the already-uploaded GPU
    /// source texture (`upload_source = false`) when the source frame index has not changed.
    pub fn render_preview_rgba_with_upload(
        &mut self,
        input: &FrameRenderInput<'_>,
        upload_source: bool,
        out_rgba: &mut Vec<u8>,
    ) -> Result<(u32, u32), RenderError> {
        let mut preview_input = *input;
        preview_input.is_export = false;
        self.render_frame_into_inner(&preview_input, upload_source, out_rgba)?;
        Ok(self.output_dimensions())
    }

    /// Renders a single studio frame and writes it directly to disk as an 8-bit RGBA PNG.
    pub fn render_frame_to_png(
        &mut self,
        input: &FrameRenderInput<'_>,
        path: &Path,
    ) -> Result<(), RenderError> {
        let rgba = self.render_frame(input)?;
        Self::save_rgba_png(path, self.output_width, self.output_height, &rgba)
    }

    pub fn save_rgba_png(
        path: &Path,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::InvalidDimensions { width, height });
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or(RenderError::InvalidDimensions { width, height })?;
        if rgba.len() != expected {
            return Err(RenderError::InvalidBufferSize {
                expected,
                actual: rgba.len(),
            });
        }

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let file = File::create(path)?;
        let writer = BufWriter::new(file);
        let mut encoder = png::Encoder::new(writer, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut png_writer = encoder
            .write_header()
            .map_err(|e| RenderError::PngEncode(e.to_string()))?;
        png_writer
            .write_image_data(rgba)
            .map_err(|e| RenderError::PngEncode(e.to_string()))?;
        Ok(())
    }
}
