//! 한 연결에서 다음에 완성될 화면 한 장에만 대응한다. 누락되거나 어긋나면 위치를 버린다.
use tasty_ipc::mesh_stream::MeshChunkMeta;

#[derive(Default)]
pub(super) struct Pending(Option<Cursor>);
struct Cursor {
    surface: u32,
    frame: u64,
    generation: u64,
    seq: u64,
    rect: [f32; 4],
}
impl Pending {
    pub(super) fn accept(&mut self, msg: &tasty_ipc::stream::StreamControl) -> bool {
        if let tasty_ipc::stream::StreamControl::MeshImeCursor {
            surface_id,
            frame_id,
            generation,
            frame_seq,
            cursor_rect,
        } = msg
        {
            self.set(
                *surface_id,
                *frame_id,
                *generation,
                *frame_seq,
                *cursor_rect,
            );
            true
        } else {
            false
        }
    }
    pub(super) fn set(
        &mut self,
        surface: u32,
        frame: u64,
        generation: u64,
        seq: u64,
        rect: [f32; 4],
    ) {
        self.0 = (rect.iter().all(|v| v.is_finite()) && rect[2] >= 0. && rect[3] >= 0.).then_some(
            Cursor {
                surface,
                frame,
                generation,
                seq,
                rect,
            },
        );
    }
    pub(super) fn take(&mut self, m: &MeshChunkMeta) -> Option<[f32; 4]> {
        self.0
            .take()
            .filter(|c| {
                c.surface == m.surface_id
                    && c.frame == m.frame_id
                    && c.generation == m.generation
                    && c.seq == m.frame_seq
            })
            .map(|c| c.rect)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_matching_complete_frame_gets_the_caret() {
        let meta = MeshChunkMeta {
            surface_id: 3,
            frame_id: 4,
            generation: 5,
            frame_seq: 6,
            chunk_index: 0,
            chunk_count: 1,
            total_len: 1,
            full_textures: true,
        };
        let mut slot = Pending::default();
        let rect = [12., 14., 1., 22.];
        for (sid, f, g, s) in [(1, 4, 5, 6), (3, 1, 5, 6), (3, 4, 1, 6), (3, 4, 5, 1)] {
            slot.set(sid, f, g, s, rect);
            assert_eq!(slot.take(&meta), None);
        }
        slot.set(3, 4, 5, 6, rect);
        assert_eq!(slot.take(&meta), Some(rect));
        assert_eq!(slot.take(&meta), None);
        slot.set(3, 4, 5, 6, [f32::NAN; 4]);
        assert_eq!(slot.take(&meta), None);
    }
}
