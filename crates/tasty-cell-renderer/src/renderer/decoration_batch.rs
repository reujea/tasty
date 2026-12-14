//! 선이 있는 영역만 모은다. 글리프 앞뒤 두 층은 같은 파이프라인을 쓴다.
use super::{PhysicalRect, clip_scissor, types::LineInstance};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Decorations {
    pub under: LineBatch,
    pub over: LineBatch,
}

#[derive(Default)]
pub(super) struct LineBatch {
    pub instances: Vec<LineInstance>,
    ranges: Vec<(PhysicalRect, Range<u32>)>,
    buffer: Option<wgpu::Buffer>,
}

impl LineBatch {
    pub fn clear(&mut self) {
        self.instances.clear();
        self.ranges.clear();
    }

    pub fn finish_surface(&mut self, rect: PhysicalRect) -> &[LineInstance] {
        let start = self.ranges.last().map_or(0, |(_, range)| range.end);
        let end = self.instances.len() as u32;
        if start < end {
            self.ranges.push((rect, start..end));
        }
        &self.instances[start as usize..]
    }

    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.instances.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.instances);
        let size = bytes.len() as u64;
        if self.buffer.as_ref().is_none_or(|b| b.size() < size) {
            let limit = device.limits().max_buffer_size;
            if size > limit {
                tracing::warn!("Decoration buffer exceeds device limit ({size} > {limit})");
                self.ranges.clear();
                return;
            }
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cell_lines"),
                size: size.next_power_of_two().min(limit),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.buffer {
            queue.write_buffer(buffer, 0, bytes);
        }
    }

    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        pipeline: &'a wgpu::RenderPipeline,
        group: &'a wgpu::BindGroup,
        width: u32,
        height: u32,
    ) -> u32 {
        let Some(buffer) = &self.buffer else { return 0 };
        if self.ranges.is_empty() {
            return 0;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        for (rect, range) in &self.ranges {
            let (x, y, w, h) = clip_scissor(rect, width, height);
            pass.set_scissor_rect(x, y, w, h);
            pass.draw(0..6, range.clone());
        }
        self.ranges.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BgInstance, PhysicalPx};
    use super::*;
    use bytemuck::Zeroable;

    #[test]
    fn only_decorated_surfaces_create_ranges_and_clear_drops_them() {
        assert_eq!(size_of::<BgInstance>(), 32);
        let rect = PhysicalRect {
            x: PhysicalPx(0.),
            y: PhysicalPx(0.),
            width: PhysicalPx(50.),
            height: PhysicalPx(50.),
        };
        let mut batch = LineBatch::default();
        assert!(batch.finish_surface(rect).is_empty());
        batch.instances.extend([LineInstance::zeroed(); 10]);
        assert_eq!(batch.finish_surface(rect).len(), 10);
        assert!(batch.finish_surface(rect).is_empty());
        batch.instances.push(LineInstance::zeroed());
        assert_eq!(batch.finish_surface(rect).len(), 1);
        assert_eq!(batch.ranges.len(), 2);
        assert_eq!(batch.ranges[0].1, 0..10);
        assert_eq!(batch.ranges[1].1, 10..11);
        batch.clear();
        assert!(batch.finish_surface(rect).is_empty());
        assert!(batch.ranges.is_empty());
    }
}
