//! Answering a server's `NEED_ASSET`.
//!
//! The scene names an HDR map
//! by content hash and the server does not have it yet, so the connection thread that
//! owns the stream sends the exact bytes (`write_asset_message_with_hash`) before
//! reading on. Both connection lifecycles (one-shot and persistent) answer through
//! [`AssetAsk::answer`].

use crate::bridge::remote::hdr_asset;
use pleochroma_net::{
    SceneState,
    messages::{ContentHash, hash_hex},
};
use std::io::Write;

/// What a request may still be asked for: the one map its scene names, once.
#[derive(Default)]
pub(super) struct AssetAsk {
    named: Option<ContentHash>,
    answered: bool,
}

impl AssetAsk {
    /// The rule of a request that renders `scene`.
    #[must_use]
    pub(super) fn for_scene(scene: &SceneState) -> Self {
        Self {
            named: scene.hdr().map(|hdr| hdr.content_hash),
            answered: false,
        }
    }

    /// Sends the map `hash` on `stream` when the scene names it and it was not asked for before.
    ///
    /// # Errors
    ///
    /// A sentence that says why the question is refused or why the map could not be sent. The
    /// caller fails the request with it.
    pub(super) fn answer<W: Write>(
        &mut self,
        stream: &mut W,
        hash: &ContentHash,
    ) -> Result<(), String> {
        if self.named != Some(*hash) {
            return Err("The coordinator asked for an HDR map this picture does not use.".to_owned());
        }
        if self.answered {
            return Err("The coordinator asked twice for the same HDR map.".to_owned());
        }
        self.answered = true;
        send_requested_asset(stream, hash)
    }
}

/// Sends the bytes of the loaded HDR map whose SHA-256 is `hash` as one `ASSET`
/// message.
///
/// # Errors
///
/// A human-readable reason when no loaded map has that hash, its file cannot be re-read
/// or changed since it was loaded (see `hdr_asset::HdrAsset::upload_bytes`), or writing
/// fails.
fn send_requested_asset<W: Write>(
    stream: &mut W,
    hash: &ContentHash,
) -> Result<(), String> {
    let asset = hdr_asset::asset_by_hash(hash).ok_or_else(|| {
        format!(
            "The coordinator asked for an HDR map that is not loaded here ({}).",
            hash_hex(hash)
        )
    })?;
    let bytes = asset.upload_bytes()?;
    tracing::info!(
        "sending HDR map {} ({} bytes) to the remote",
        hash_hex(hash),
        bytes.len()
    );
    // The map is cached under its hash, so the bytes are not hashed a second time.
    pleochroma_net::messages::write_asset_message_with_hash(stream, &bytes, hash)
        .map_err(|error| format!("The HDR map could not be sent to the coordinator: {error}"))
}

/// A loaded 6 x 4 HDR map from a temporary file called `name`, with the bytes of that file.
/// The file is removed again: a map this small keeps its bytes in memory for an upload.
#[cfg(test)]
pub(super) fn small_map(
    name: &str,
) -> (
    std::sync::Arc<pleochroma::renderer::env_map::EnvironmentMap>,
    std::sync::Arc<hdr_asset::HdrAsset>,
    Vec<u8>,
) {
    flat_map(name, [0.25, 0.5, 1.0])
}

/// [`small_map`] with every pixel `pixel`.
#[cfg(test)]
fn flat_map(
    name: &str,
    pixel: [f32; 3],
) -> (
    std::sync::Arc<pleochroma::renderer::env_map::EnvironmentMap>,
    std::sync::Arc<hdr_asset::HdrAsset>,
    Vec<u8>,
) {
    let pixels = vec![image::Rgb(pixel); 24];
    let mut bytes = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut bytes)
        .encode(&pixels, 6, 4)
        .unwrap();
    let path = std::env::temp_dir().join(format!(
        "pleochroma-cut-{name}-{}.hdr",
        std::process::id()
    ));
    std::fs::write(&path, &bytes).unwrap();
    let (map, asset) = hdr_asset::load_hdr_file(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    (map, asset, bytes)
}

/// `request` lit by the HDR map of `content_hash`, 6 x 4 like [`small_map`].
#[cfg(test)]
pub(super) fn lit_by(
    mut request: crate::bridge::remote::remote_render::RemoteRenderRequest,
    content_hash: ContentHash,
) -> crate::bridge::remote::remote_render::RemoteRenderRequest {
    std::sync::Arc::make_mut(&mut request.scene).environment = pleochroma_net::scene::SceneEnvironment::Hdr(
        pleochroma_net::scene::HdrEnvironment {
            content_hash,
            width: 6,
            height: 4,
        },
    );
    request
}

/// Reads a scripted coordinator's connection to its end and counts the maps on it.
#[cfg(test)]
pub(super) fn count_maps(stream: &mut crate::bridge::remote::scripted_peer::PeerStream) -> u32 {
    use pleochroma_net::messages::{ClientMessage, read_asset_payload, read_message};
    let mut maps = 0;
    while let Ok(message) = read_message(stream) {
        if let ClientMessage::Asset(header) = message {
            read_asset_payload(stream, &header).expect("its bytes");
            maps += 1;
        }
    }
    maps
}

/// The script of a coordinator that asks twice: it reads the request, asks for the map, reads
/// it, asks again and reads until the client hangs up. Sends how many maps it got.
#[cfg(test)]
pub(super) fn ask_twice(
    stream: &mut crate::bridge::remote::scripted_peer::PeerStream,
    content_hash: ContentHash,
    maps: &std::sync::mpsc::Sender<u32>,
) {
    use pleochroma_net::messages::{
        ClientMessage, StreamEvent, read_asset_payload, read_control_message, read_message,
        write_stream_event,
    };
    let Ok(ClientMessage::RenderRequest(_)) = read_control_message(stream) else {
        panic!("a render request comes first");
    };
    let need = StreamEvent::NeedAsset { content_hash };
    write_stream_event(&mut *stream, &need, None).expect("the question");
    stream.flush().expect("sent");
    let Ok(ClientMessage::Asset(header)) = read_message(stream) else {
        panic!("the map comes next");
    };
    read_asset_payload(stream, &header).expect("its bytes");
    write_stream_event(&mut *stream, &need, None).expect("the second question");
    stream.flush().expect("sent");
    let more = count_maps(stream);
    maps.send(1 + more).expect("the test listens");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bridge::remote::scripted_peer::render_request, settings::WorkerSettings};
    use pleochroma_net::messages::{ClientMessage, content_hash, read_asset_payload};

    #[test]
    fn a_request_answers_for_its_own_map_once() {
        let (_first_map, first, first_bytes) = flat_map("asset-ask-first", [0.25; 3]);
        let (_second_map, second, _) = flat_map("asset-ask-second", [0.75; 3]);
        let request = || render_request(&WorkerSettings::default(), 1, 8);
        let studio = request();
        let named = lit_by(request(), *first.content_hash());
        let not_used = "The coordinator asked for an HDR map this picture does not use.";
        let mut wire = Vec::new();
        let mut ask = AssetAsk::for_scene(&named.scene);

        let refused = ask.answer(&mut wire, second.content_hash());
        assert_eq!(refused, Err(not_used.to_owned()));
        assert_eq!(wire, [] as [u8; 0]);

        assert_eq!(ask.answer(&mut wire, first.content_hash()), Ok(()));
        let mut cursor = std::io::Cursor::new(wire.as_slice());
        let ClientMessage::Asset(header) =
            pleochroma_net::messages::read_message(&mut cursor).unwrap()
        else {
            panic!("expected an ASSET message");
        };
        assert_eq!(&header.content_hash, first.content_hash());
        assert_eq!(
            read_asset_payload(&mut cursor, &header).unwrap(),
            first_bytes
        );
        assert_eq!(cursor.position(), wire.len() as u64, "one message");

        let sent = wire.len();
        assert_eq!(
            ask.answer(&mut wire, first.content_hash()),
            Err("The coordinator asked twice for the same HDR map.".to_owned())
        );
        assert_eq!(wire.len(), sent);

        for mut none in [AssetAsk::default(), AssetAsk::for_scene(&studio.scene)] {
            let refused = none.answer(&mut wire, first.content_hash());
            assert_eq!(refused, Err(not_used.to_owned()));
        }

        let unloaded = lit_by(request(), [0xCD; 32]);
        let error = AssetAsk::for_scene(&unloaded.scene)
            .answer(&mut wire, &[0xCD; 32])
            .unwrap_err();
        assert!(error.contains("not loaded"), "{error}");
        assert_eq!(wire.len(), sent);
    }

    #[test]
    fn a_loaded_map_is_sent_as_one_verified_asset_message() {
        let (_map, asset, bytes) = small_map("asset-upload");

        let mut wire = Vec::new();
        send_requested_asset(&mut wire, asset.content_hash()).unwrap();
        let mut cursor = std::io::Cursor::new(wire);
        let ClientMessage::Asset(header) =
            pleochroma_net::messages::read_message(&mut cursor).unwrap()
        else {
            panic!("expected an ASSET message");
        };
        assert_eq!(header.content_hash, content_hash(&bytes));
        assert_eq!(read_asset_payload(&mut cursor, &header).unwrap(), bytes);

        let err = send_requested_asset(&mut Vec::new(), &[0xCD; 32]).unwrap_err();
        assert!(err.contains("not loaded"), "{err}");
    }
}
