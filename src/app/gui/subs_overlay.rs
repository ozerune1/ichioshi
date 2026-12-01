//! Subtitles (libass's picture of them) over the video, drawn by the GPU
//! from their pixels: one texture, written each time they change, in the
//! frame they're shown.
//!
//! (They were an iced image. iced uploads an image of over 2 MiB on another
//! thread first, and leaves it out until it's there: a subtitle picture is
//! the picture's size, 8 MB at 1080p, so each change left them out for a
//! frame or more. Dialogue, changing every few seconds, blinked; signs and
//! karaoke, changing every frame, flickered.)

use iced::widget::shader::{self, Viewport};
use iced::{Element, Fill, Rectangle, mouse, wgpu};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The subtitles' picture: RGBA (straight alpha), the size of the video's
/// picture on screen, in pixels.
#[derive(Clone)]
pub struct SubsFrame {
    /// Which drawing it is (each new one, uploaded once).
    generation: u64,
    size: (u32, u32),
    pixels: Arc<Vec<u8>>,
}

impl SubsFrame {
    pub fn new(size: (u32, u32), pixels: Vec<u8>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            size,
            pixels: Arc::new(pixels),
        }
    }

    /// Whether it can be drawn (its pixels the size says).
    fn whole(&self) -> bool {
        let (w, h) = self.size;
        w > 0 && h > 0 && self.pixels.len() == w as usize * h as usize * 4
    }
}

impl std::fmt::Debug for SubsFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubsFrame")
            .field("generation", &self.generation)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// The subtitles over the whole area, fitted in it as the video is
/// (centred, their aspect kept).
pub fn view<'a, Message: 'a>(frame: &SubsFrame) -> Element<'a, Message> {
    iced::widget::shader(Program(frame.clone()))
        .width(Fill)
        .height(Fill)
        .into()
}

struct Program(SubsFrame);

impl<Message> shader::Program<Message> for Program {
    type State = ();
    type Primitive = Primitive;

    fn draw(&self, _: &(), _: mouse::Cursor, _: Rectangle) -> Primitive {
        Primitive(self.0.clone())
    }
}

#[derive(Debug)]
pub struct Primitive(SubsFrame);

/// Where the picture goes in the area, as wgpu's clip space has it (the
/// area from -1 to 1, y up): left, top, right, bottom.
fn placed(size: (u32, u32), bounds: Rectangle) -> [f32; 4] {
    let (w, h) = (size.0 as f32, size.1 as f32);
    if w <= 0.0 || h <= 0.0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return [0.0; 4];
    }
    let s = (bounds.width / w).min(bounds.height / h);
    let (fw, fh) = (w * s, h * s);
    let (x, y) = ((bounds.width - fw) / 2.0, (bounds.height - fh) / 2.0);
    let ndc_x = |px: f32| px / bounds.width * 2.0 - 1.0;
    let ndc_y = |px: f32| 1.0 - px / bounds.height * 2.0;
    [ndc_x(x), ndc_y(y), ndc_x(x + fw), ndc_y(y + fh)]
}

impl shader::Primitive for Primitive {
    type Pipeline = Pipeline;

    fn prepare(
        &self,
        pipeline: &mut Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        _viewport: &Viewport,
    ) {
        if !self.0.whole() {
            return;
        }
        pipeline.upload(device, queue, &self.0);
        let rect = placed(self.0.size, *bounds);
        let bytes: Vec<u8> = rect.iter().flat_map(|f| f.to_le_bytes()).collect();
        queue.write_buffer(&pipeline.rect, 0, &bytes);
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        // (iced has set the pass's viewport to the area, its scissor to
        // what of it shows.)
        let Some(texture) = &pipeline.texture else {
            return true;
        };
        if !self.0.whole() || texture.generation != self.0.generation {
            return true;
        }
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &texture.bind_group, &[]);
        pass.draw(0..6, 0..1);
        true
    }
}

/// The texture the subtitles are in (the last ones uploaded).
struct Texture {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    size: (u32, u32),
    generation: u64,
}

pub struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Where the picture goes (see `placed`).
    rect: wgpu::Buffer,
    format: wgpu::TextureFormat,
    texture: Option<Texture>,
}

impl Pipeline {
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &SubsFrame) {
        if self
            .texture
            .as_ref()
            .is_some_and(|t| t.generation == frame.generation)
        {
            return;
        }
        let (w, h) = frame.size;
        if self.texture.as_ref().is_none_or(|t| t.size != frame.size) {
            if let Some(old) = self.texture.take() {
                old.texture.destroy();
            }
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ichioshi subtitles"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ichioshi subtitles"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.rect.as_entire_binding(),
                    },
                ],
            });
            self.texture = Some(Texture {
                texture,
                bind_group,
                size: frame.size,
                generation: 0,
            });
        }
        let Some(t) = self.texture.as_mut() else {
            return;
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &frame.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        t.generation = frame.generation;
    }
}

impl shader::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ichioshi subtitles"),
            source: wgpu::ShaderSource::Wgsl(include_str!("subs_overlay.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ichioshi subtitles"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ichioshi subtitles"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ichioshi subtitles"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                // Blended as iced blends images (straight alpha), so they
                // look as they did.
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ichioshi subtitles"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let rect = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ichioshi subtitles"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            sampler,
            rect,
            // (As iced's images: decoded from sRGB where the window is.)
            format: if format.is_srgb() {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            texture: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_as_the_video_is() {
        // The same shape as the area: all of it.
        let r = placed(
            (1920, 1080),
            Rectangle::new((0.0, 0.0).into(), (960.0, 540.0).into()),
        );
        assert_eq!(r, [-1.0, 1.0, 1.0, -1.0]);
        // A taller area: centred, bars above and below.
        let r = placed(
            (1920, 1080),
            Rectangle::new((0.0, 0.0).into(), (960.0, 1080.0).into()),
        );
        assert_eq!(r, [-1.0, 0.5, 1.0, -0.5]);
        // Nothing to place.
        assert_eq!(
            placed(
                (0, 0),
                Rectangle::new((0.0, 0.0).into(), (10.0, 10.0).into())
            ),
            [0.0; 4]
        );
    }

    #[test]
    fn each_drawing_is_new() {
        let a = SubsFrame::new((2, 1), vec![0; 8]);
        let b = SubsFrame::new((2, 1), vec![0; 8]);
        assert_ne!(a.generation, b.generation);
        assert!(a.whole());
        assert!(!SubsFrame::new((2, 2), vec![0; 8]).whole());
    }
}
