use eframe::{
    egui::{Color32, PaintCallbackInfo, Pos2, Rect, Vec2},
    egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor},
};
use wgpu::*;

// A single instanced triangle strip per mark. For a disk the endpoints coincide
// and the extent is its radius; for a line it's a perpendicular half-width.
pub struct Batch {
    slot: usize,
    scale: Vec2,
    center: Pos2,
    instances: Vec<[f32; 7]>,
}
impl Batch {
    pub fn new(rect: Rect, capacity: usize, slot: usize) -> Self {
        Self {
            slot,
            scale: Vec2::new(2., -2.) / rect.size(),
            center: rect.center(),
            instances: Vec::with_capacity(capacity),
        }
    }
    pub fn edge(&mut self, a: Pos2, b: Pos2, width: f32, color: Color32) {
        let extent = (b - a).normalized().rot90() * (0.5 * width);
        if a != b {
            self.push(a, b, extent, color)
        }
    }
    pub fn disk(&mut self, p: Pos2, r: f32, color: Color32) {
        self.push(p, p, Vec2::splat(r), color)
    }
    fn push(&mut self, a: Pos2, b: Pos2, extent: Vec2, color: Color32) {
        let a = (a - self.center) * self.scale;
        let b = (b - self.center) * self.scale;
        let e = extent * self.scale;
        self.instances.push([
            a.x,
            a.y,
            b.x,
            b.y,
            e.x,
            e.y,
            f32::from_ne_bytes(color.to_array()),
        ])
    }
}
struct Resources {
    pipeline: RenderPipeline,
    // All callbacks prepare before any paint call. Never overwrite the other pane's instances.
    buffers: [Option<Buffer>; 8],
}
pub fn init(state: &RenderState) {
    let shader = state
        .device
        .create_shader_module(include_wgsl!("graph.wgsl"));
    let attributes =
        vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Unorm8x4];
    let vertices = VertexBufferLayout {
        array_stride: std::mem::size_of::<[f32; 7]>() as u64,
        step_mode: VertexStepMode::Instance,
        attributes: &attributes,
    };
    let pipeline = state
        .device
        .create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Graph marks"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[vertices],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState {
                    format: state.target_format,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
    state.renderer.write().callback_resources.insert(Resources {
        pipeline,
        buffers: Default::default(),
    });
}
impl CallbackTrait for Batch {
    fn prepare(
        &self,
        device: &Device,
        queue: &Queue,
        _: &ScreenDescriptor,
        _: &mut CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<CommandBuffer> {
        let r = resources.get_mut::<Resources>().unwrap();
        let data = bytemuck::cast_slice(&self.instances);
        if !data.is_empty() {
            let len = data.len() as u64;
            let buffer = &mut r.buffers[self.slot];
            if buffer.as_ref().is_none_or(|buf| buf.size() < len) {
                *buffer = Some(device.create_buffer(&BufferDescriptor {
                    label: Some("Graph instances"),
                    size: len.next_power_of_two(),
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            queue.write_buffer(buffer.as_ref().unwrap(), 0, data);
        }
        vec![]
    }
    fn paint(
        &self,
        _: PaintCallbackInfo,
        pass: &mut RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let r = resources.get::<Resources>().unwrap();
        if let Some(buf) = &r.buffers[self.slot] {
            pass.set_pipeline(&r.pipeline);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..4, 0..self.instances.len() as u32)
        }
    }
}
