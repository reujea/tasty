//! Large client input uses the mesh chunk codec in the reverse direction.
//! Keep one assembly per ordered connection. Never dispatch a partial paste.
use crate::mesh_stream::{
    MESH_CHUNK_MAX_PAYLOAD, MeshChunkMeta, decode_mesh_chunk, split_mesh_frame,
};
use crate::stream::{MAX_FRAME_LEN, StreamControl};
use tasty_plugin_protocol::protocol::RawInputWire;

pub const CAPABILITY: &str = "mesh_input_chunks";
/// Bound the serialized input, including JSON escaping and event metadata.
pub const MAX_INPUT: usize = 8 * 1024 * 1024;

pub fn chunks(
    surface_id: u32,
    frame_id: u64,
    payload: Vec<u8>,
    negotiated: bool,
) -> anyhow::Result<Vec<Vec<u8>>> {
    anyhow::ensure!(
        payload.len() > MAX_FRAME_LEN as usize,
        "small mesh input belongs in a Control frame"
    );
    anyhow::ensure!(negotiated, "remote Tasty does not support large mesh input");
    anyhow::ensure!(
        payload.len() <= MAX_INPUT,
        "mesh input exceeds the assembly limit"
    );
    Ok(split_mesh_frame(
        surface_id, frame_id, 0, 0, false, &payload,
    ))
}

#[derive(Default)]
pub struct InputAssembly(Option<(MeshChunkMeta, Vec<u8>)>);

impl InputAssembly {
    pub fn push(&mut self, bytes: &[u8]) -> Option<(u32, RawInputWire)> {
        let pending = self.0.take();
        let (mut meta, part) = decode_mesh_chunk(bytes)?;
        let len = meta.total_len as usize;
        if len <= MAX_FRAME_LEN as usize
            || len > MAX_INPUT
            || meta.chunk_count as usize != len.div_ceil(MESH_CHUNK_MAX_PAYLOAD)
            || meta.chunk_index >= meta.chunk_count
        {
            return None;
        }
        let mut body = if meta.chunk_index == 0 {
            Vec::new()
        } else {
            let (expected, body) = pending?;
            if meta != expected {
                return None;
            }
            body
        };
        if part.len() != (len - body.len()).min(MESH_CHUNK_MAX_PAYLOAD) {
            return None;
        }
        body.extend_from_slice(part);
        meta.chunk_index += 1;
        if meta.chunk_index < meta.chunk_count {
            self.0 = Some((meta, body));
            return None;
        }
        match serde_json::from_slice(&body) {
            Ok(StreamControl::MeshInput { surface_id, input }) if surface_id == meta.surface_id => {
                Some((surface_id, input))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::{StreamTag, read_frame, write_frame};
    use tasty_plugin_protocol::{EditRequestWire, RawInputEventWire};

    fn paste() -> RawInputWire {
        RawInputWire {
            focused: true,
            events: vec![
                RawInputEventWire::PointerMoved { x: 1., y: 2. },
                RawInputEventWire::EditRequest {
                    edit_id: 42,
                    edit: EditRequestWire::PasteText {
                        text: "한글\0𐐀".repeat(180_000),
                    },
                },
            ],
            ..Default::default()
        }
    }

    fn payload() -> Vec<u8> {
        serde_json::to_vec(&StreamControl::MeshInput {
            surface_id: 7,
            input: paste(),
        })
        .unwrap()
    }

    #[test]
    fn large_paste_survives_the_transport_as_one_ordered_input() {
        let parts = chunks(7, 1, payload(), true).unwrap();
        assert!(parts.len() >= 3);
        let mut assembly = InputAssembly::default();
        for (i, part) in parts.iter().enumerate() {
            let mut buf = Vec::new();
            write_frame(&mut buf, StreamTag::MeshData, part).unwrap();
            let frame = read_frame(&mut buf.as_slice()).unwrap();
            let result = assembly.push(&frame.payload);
            if i + 1 == parts.len() {
                assert_eq!(result, Some((7, paste())));
            } else {
                assert!(result.is_none());
            }
        }
    }

    #[test]
    fn gaps_duplicates_and_other_transfers_never_complete_a_paste() {
        let a = chunks(7, 1, payload(), true).unwrap();
        let b = chunks(7, 2, payload(), true).unwrap();
        assert_eq!(a.len(), 3);
        for sequence in [
            [&a[0], &a[2], &a[1]],
            [&a[0], &b[1], &a[2]],
            [&a[0], &a[1], &b[2]],
            [&a[0], &a[1], &a[1]],
        ] {
            let mut assembly = InputAssembly::default();
            for part in sequence {
                assert!(assembly.push(part).is_none());
            }
            assert!(assembly.push(&a[2]).is_none());
            assert_eq!(b.iter().filter_map(|p| assembly.push(p)).count(), 1);
        }
    }

    #[test]
    fn a_changed_surface_or_truncated_body_is_dropped() {
        let mut assembly = InputAssembly::default();
        for part in chunks(8, 1, payload(), true).unwrap() {
            assert!(assembly.push(&part).is_none());
        }
        let mut parts = chunks(7, 2, payload(), true).unwrap();
        parts.last_mut().unwrap().pop();
        for part in parts {
            assert!(assembly.push(&part).is_none());
        }
    }
}
