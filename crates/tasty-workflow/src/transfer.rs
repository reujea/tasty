//! A connection owns at most one in-flight Git pack. No path or transfer
//! handle crosses the wire. Losing the connection discards the partial pack.
use super::*;
const CHUNK: usize = 384 * 1024;
const LIMIT: usize = 128 * 1024 * 1024;

#[derive(Default)]
pub struct Transfer {
    upload: String,
    download: String,
}

fn valid(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= CHUNK
        && part
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
}

impl Transfer {
    pub(super) fn receive(&mut self, params: &mut Value) -> Result<Option<Value>> {
        if let Some(offset) = params.get("read") {
            let index = serde_json::from_value::<usize>(offset.clone())?;
            ensure!(index < self.download.len(), "invalid download offset");
            let end = (index + CHUNK).min(self.download.len());
            return Ok(Some(json!({"data":self.download[index..end]})));
        }
        if let Some(data) = params.get("write").and_then(Value::as_str) {
            ensure!(
                params["offset"] == self.upload.len()
                    && valid(data)
                    && self.upload.len() + data.len() <= LIMIT,
                "invalid upload part"
            );
            self.upload.push_str(data);
            return Ok(Some(json!({"offset":self.upload.len()})));
        }
        if let Some(expected) = params.get("uploaded") {
            ensure!(
                expected == &digest(self.upload.as_bytes()) && params["request"]["op"] == "place",
                "invalid upload digest"
            );
            params["request"]["pack"] = Value::String(std::mem::take(&mut self.upload));
        }
        Ok(None)
    }
    pub(super) fn respond(&mut self, mut reply: Value) -> Result<Value> {
        if reply["pack"].as_str().is_some_and(|p| p.len() > CHUNK) {
            let Value::String(pack) = reply["pack"].take() else {
                unreachable!()
            };
            ensure!(
                pack.len() <= LIMIT && pack.is_ascii(),
                "pack exceeds transfer limit"
            );
            reply["download"] = json!({"bytes":pack.len(),"digest":digest(pack.as_bytes())});
            self.download = pack;
        }
        Ok(reply)
    }
}

pub(super) fn exchange(
    mut request: Value,
    mut call: impl FnMut(Value) -> Result<Value>,
) -> Result<Value> {
    if request["request"]["pack"]
        .as_str()
        .is_some_and(|p| p.len() > CHUNK)
    {
        let Value::String(pack) = request["request"]["pack"].take() else {
            unreachable!()
        };
        ensure!(pack.len() <= LIMIT, "pack exceeds transfer limit");
        for offset in (0..pack.len()).step_by(CHUNK) {
            let end = (offset + CHUNK).min(pack.len());
            let response = call(json!({"write":pack[offset..end],"offset":offset}))?;
            ensure!(response["offset"] == end, "upload interrupted");
        }
        request["uploaded"] = json!(digest(pack.as_bytes()));
    }
    let mut reply = call(request)?;
    if let Some(download) = reply.get("download") {
        let bytes = serde_json::from_value::<usize>(download["bytes"].clone())?;
        ensure!(bytes <= LIMIT, "download exceeds transfer limit");
        let mut pack = String::new();
        while pack.len() < bytes {
            let chunk = call(json!({"read":pack.len()}))?;
            let data = chunk["data"].as_str().context("missing chunk")?;
            ensure!(
                valid(data) && data.len() == CHUNK.min(bytes - pack.len()),
                "invalid download part"
            );
            pack.push_str(data);
        }
        ensure!(
            download["digest"] == digest(pack.as_bytes()),
            "download digest mismatch"
        );
        reply["pack"] = Value::String(pack);
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chunks_round_trip_and_partial_transfers_cannot_cross_connections() -> Result<()> {
        let mut server = Transfer::default();
        let data = "A".repeat(CHUNK * 3 + 4);
        let request = json!({"request":{"op":"place","pack":data}});
        let response = exchange(request, |mut frame| {
            ensure!(frame.to_string().len() < 1024 * 1024, "frame too large");
            if let Some(answer) = server.receive(&mut frame)? {
                return Ok(answer);
            }
            assert_eq!(frame["request"]["pack"], data);
            server.respond(json!({"pack":data}))
        })?;
        assert_eq!(response["pack"], data);
        let mut other = Transfer::default();
        assert!(other.receive(&mut json!({"read":0})).is_err());
        assert!(
            other
                .receive(&mut json!({"offset":2,"write":"abcd"}))
                .is_err()
        );
        assert!(
            other
                .receive(&mut json!({"request":{"op":"place"},"uploaded":"wrong"}))
                .is_err()
        );
        Ok(())
    }
}
