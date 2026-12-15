use eframe::{
    egui::{Color32, PaintCallbackInfo, Pos2, Rect, Vec2},
    egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor},
};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use wgpu::*;

static NEXT_GEOMETRY_EPOCH: AtomicU64 = AtomicU64::new(1);
static NEXT_DEVICE_EPOCH: AtomicU64 = AtomicU64::new(1);

// Tracks the last submitted ordered mark bytes for one canvas slot so identical
// frames keep the same geometry epoch and skip redundant GPU buffer uploads.
pub struct SlotCache {
    geometry_epoch: u64,
    last: Arc<[[f32; 7]]>,
}
impl Default for SlotCache {
    fn default() -> Self {
        Self {
            geometry_epoch: 0,
            last: Arc::from([]),
        }
    }
}

// A single instanced triangle strip per mark. For a disk the endpoints coincide
// and the extent is its radius; for a line it's a perpendicular half-width.
pub struct Batch {
    slot: usize,
    scale: Vec2,
    center: Pos2,
    instances: Vec<[f32; 7]>,
}
impl Batch {
    pub fn from_scratch(
        rect: Rect,
        capacity: usize,
        slot: usize,
        mut scratch: Vec<[f32; 7]>,
    ) -> Self {
        scratch.clear();
        if scratch.capacity() < capacity {
            scratch.reserve(capacity - scratch.len());
        }
        Self {
            slot,
            scale: Vec2::new(2., -2.) / rect.size(),
            center: rect.center(),
            instances: scratch,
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
    pub fn commit(self, cache: &mut SlotCache) -> (Draw, Vec<[f32; 7]>) {
        let same_bytes = cache.geometry_epoch != 0
            && bytemuck::cast_slice::<[f32; 7], u8>(&self.instances)
                == bytemuck::cast_slice::<[f32; 7], u8>(&cache.last);
        if !same_bytes {
            cache.geometry_epoch = NEXT_GEOMETRY_EPOCH.fetch_add(1, Ordering::Relaxed);
            cache.last = Arc::from(self.instances.as_slice());
        }
        let draw = Draw {
            slot: self.slot,
            geometry_epoch: cache.geometry_epoch,
            instances: cache.last.clone(),
        };
        (draw, self.instances)
    }
}

pub struct Draw {
    slot: usize,
    geometry_epoch: u64,
    instances: Arc<[[f32; 7]]>,
}

#[derive(Default)]
struct SlotState {
    buffer: Option<Buffer>,
    geometry_epoch: u64,
    device_epoch: u64,
    count: u32,
}
impl SlotState {
    fn matches(&self, geometry_epoch: u64, device_epoch: u64, count: u32) -> bool {
        geometry_epoch != 0
            && self.buffer.is_some()
            && self.geometry_epoch == geometry_epoch
            && self.device_epoch == device_epoch
            && self.count == count
    }
    fn record(&mut self, geometry_epoch: u64, device_epoch: u64, count: u32) {
        self.geometry_epoch = geometry_epoch;
        self.device_epoch = device_epoch;
        self.count = count;
    }
}

struct Resources {
    pipeline: RenderPipeline,
    device_epoch: u64,
    // All callbacks prepare before any paint call. Never overwrite the other pane's instances.
    slots: [SlotState; 8],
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
        device_epoch: NEXT_DEVICE_EPOCH.fetch_add(1, Ordering::Relaxed),
        slots: Default::default(),
    });
}
impl CallbackTrait for Draw {
    fn prepare(
        &self,
        device: &Device,
        queue: &Queue,
        _: &ScreenDescriptor,
        _: &mut CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<CommandBuffer> {
        let r = resources.get_mut::<Resources>().unwrap();
        let slot = &mut r.slots[self.slot];
        let count = self.instances.len() as u32;
        if count == 0 {
            slot.record(self.geometry_epoch, r.device_epoch, 0);
            return vec![];
        }
        if !slot.matches(self.geometry_epoch, r.device_epoch, count) {
            let data = bytemuck::cast_slice(&self.instances);
            let len = data.len() as u64;
            if slot.buffer.as_ref().is_none_or(|buf| buf.size() < len) {
                slot.buffer = Some(device.create_buffer(&BufferDescriptor {
                    label: Some("Graph instances"),
                    size: len.next_power_of_two(),
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            queue.write_buffer(slot.buffer.as_ref().unwrap(), 0, data);
            slot.record(self.geometry_epoch, r.device_epoch, count);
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
        let slot = &r.slots[self.slot];
        if slot.count > 0 {
            if let Some(buf) = &slot.buffer {
                pass.set_pipeline(&r.pipeline);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..4, 0..slot.count)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_marks_keep_geometry_epoch_and_reordered_or_empty_marks_bump_it() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.));
        let mut cache = SlotCache::default();
        let mut scratch = Vec::new();

        let mut b1 = Batch::from_scratch(rect, 4, 0, scratch);
        b1.disk(Pos2::new(10., 20.), 5., Color32::WHITE);
        b1.edge(Pos2::new(10., 20.), Pos2::new(50., 60.), 1.5, Color32::GRAY);
        let (d1, returned) = b1.commit(&mut cache);
        scratch = returned;
        assert_eq!(d1.instances.len(), 2);
        assert_ne!(d1.geometry_epoch, 0);

        // Exact same marks in the same order reuse the geometry epoch and scratch capacity.
        let cap = scratch.capacity();
        let mut b2 = Batch::from_scratch(rect, 4, 0, scratch);
        b2.disk(Pos2::new(10., 20.), 5., Color32::WHITE);
        b2.edge(Pos2::new(10., 20.), Pos2::new(50., 60.), 1.5, Color32::GRAY);
        let (d2, returned) = b2.commit(&mut cache);
        scratch = returned;
        assert_eq!(d2.geometry_epoch, d1.geometry_epoch);
        assert!(scratch.capacity() >= cap);

        // Reordered marks must bump the geometry epoch.
        let mut b3 = Batch::from_scratch(rect, 4, 0, scratch);
        b3.edge(Pos2::new(10., 20.), Pos2::new(50., 60.), 1.5, Color32::GRAY);
        b3.disk(Pos2::new(10., 20.), 5., Color32::WHITE);
        let (d3, returned) = b3.commit(&mut cache);
        scratch = returned;
        assert_ne!(d3.geometry_epoch, d1.geometry_epoch);

        // Empty batch bumps epoch and updates count to 0.
        let b4 = Batch::from_scratch(rect, 0, 0, scratch);
        let (d4, _) = b4.commit(&mut cache);
        assert_ne!(d4.geometry_epoch, d3.geometry_epoch);
        assert!(d4.instances.is_empty());

        // SlotState requires matching geometry epoch, device epoch, buffer presence, and count.
        let mut slot = SlotState::default();
        assert!(!slot.matches(d1.geometry_epoch, 1, 2));
        slot.record(d1.geometry_epoch, 1, 2);
        // Without a live GPU buffer, matches is still false.
        assert!(!slot.matches(d1.geometry_epoch, 1, 2));
        slot.record(d4.geometry_epoch, 1, 0);
        assert_eq!(slot.count, 0);
    }
}
