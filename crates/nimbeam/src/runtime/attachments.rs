use crate::*;
use nimbeam_core::*;
use std::{io::Read, sync::mpsc::Sender, thread::ThreadId};
pub fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 {
        return None;
    }
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") && bytes[8..].starts_with(b"WEBP") {
        "image/webp"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes[4..].starts_with(b"ftypheic") {
        "image/heic"
    } else if bytes[4..].starts_with(b"ftypavif") {
        "image/avif"
    } else {
        return None;
    };
    decodes(bytes).then_some(mime)
}
fn push_base64(out: &mut String, data: &[u8]) {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(data.len().div_ceil(3) * 4);
    for part in data.chunks(3) {
        let mut bytes = [0; 4];
        bytes[1..=part.len()].copy_from_slice(part);
        let n = u32::from_be_bytes(bytes);
        for i in 0..4 {
            out.push(if i > part.len() {
                '='
            } else {
                TABLE[(n >> (18 - 6 * i) & 63) as usize] as char
            })
        }
    }
}
fn read_image(path: &str) -> Option<Vec<u8>> {
    if path.contains('\0') {
        return None;
    }
    let f = regular_file(path)?;
    if f.metadata().ok()?.len() > 10485760 {
        return None;
    }
    let mut bytes = vec![];
    f.take(10485761).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= 10485760).then_some(bytes)
}
pub fn encode_images(mut input: ImagePrompt) -> Vec<u8> {
    let mut paths = vec![];
    let mut blocks = String::new();
    for path in &input.prompt.files {
        if let Some(bytes) = read_image(path)
            && let Some(mime) = image_mime(&bytes)
        {
            if !blocks.is_empty() {
                blocks.push(',')
            }
            blocks.push_str(&format!(
                "{{\"type\":\"text\",\"text\":{}}},",
                serde_json::json!(format!("Image {path}"))
            ));
            blocks.push_str("{\"type\":\"image\",\"mimeType\":\"");
            blocks.push_str(mime);
            blocks.push_str("\",\"data\":\"");
            push_base64(&mut blocks, &bytes);
            blocks.push_str("\"}")
        } else {
            paths.push(path.clone())
        }
    }
    input.with_images(paths, &blocks).into_bytes()
}
pub type Encoded = (ThreadId, Vec<u8>);
pub fn image_work(
    players: &mut [Player],
    stage: &mut Stage,
    ready: impl IntoIterator<Item = Encoded>,
    tx: &Sender<Encoded>,
    wake: impl Fn() + Clone + Send + 'static,
) {
    for (id, bytes) in ready {
        if let Some(p) = players.iter_mut().find(|p| p.encoding == Some(id)) {
            p.images_ready(stage, bytes)
        }
    }
    for p in players {
        let Some(input) = p.image_prompt() else {
            continue;
        };
        let tx = tx.clone();
        let wake = wake.clone();
        let (send, receive) = std::sync::mpsc::channel();
        match std::thread::Builder::new().spawn(move || {
            if let Ok(input) = receive.recv()
                && tx
                    .send((std::thread::current().id(), encode_images(input)))
                    .is_ok()
            {
                wake()
            }
        }) {
            Ok(worker) => {
                p.encoding = Some(worker.thread().id());
                if let Err(e) = send.send(input) {
                    p.images_ready(stage, e.0.line("").into_bytes())
                }
            }
            Err(_) => p.images_ready(stage, input.line("").into_bytes()),
        }
    }
}
