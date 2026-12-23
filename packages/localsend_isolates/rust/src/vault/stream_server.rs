//! Authenticated localhost HTTP/1.1 Range streaming server for BFV1 encrypted videos.
//!
//! Binds strictly to `127.0.0.1:0` (ephemeral port). Every request must include
//! the random 256-bit per-session bearer token in the URL path:
//!   `GET /stream/<token>/<item_id>`
//!
//! Responses decrypt only the BFV1 chunks overlapping the requested HTTP Range
//! and stream them with bounded memory. Plaintext is never written to disk.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};
use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use rand::Rng;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use super::bfv1::Bfv1Reader;

/// Max plaintext bytes emitted per stream chunk (bounded memory per active video).
const STREAM_CHUNK_BYTES: usize = 256 * 1024;

#[derive(Clone)]
struct StreamState {
    token: String,
    items_dir: PathBuf,
    master_key: Zeroizing<[u8; 32]>,
    mime_types: Arc<RwLock<HashMap<String, String>>>,
}

/// Handle to a running localhost BFV1 Range streaming server.
pub struct VaultStreamServer {
    port: u16,
    state: StreamState,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl VaultStreamServer {
    /// Starts the localhost server bound to `127.0.0.1:0`.
    pub async fn start(items_dir: PathBuf, master_key: [u8; 32]) -> Result<Self> {
        let mut token_bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut token_bytes);
        let token = hex::encode(token_bytes);

        let state = StreamState {
            token,
            items_dir,
            master_key: Zeroizing::new(master_key),
            mime_types: Arc::new(RwLock::new(HashMap::new())),
        };

        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .context("Failed to bind VaultStreamServer on 127.0.0.1:0")?;
        let port = listener.local_addr()?.port();

        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        let server_state = state.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accept = listener.accept() => {
                        let Ok((stream, _peer)) = accept else {
                            continue;
                        };
                        let io = TokioIo::new(stream);
                        let svc_state = server_state.clone();
                        tokio::spawn(async move {
                            let svc = service_fn(move |req| {
                                let st = svc_state.clone();
                                async move { Ok::<_, Infallible>(handle_request(req, st).await) }
                            });
                            let _ = hyper::server::conn::http1::Builder::new()
                                .serve_connection(io, svc)
                                .await;
                        });
                    }
                }
            }
        });

        Ok(Self {
            port,
            state,
            shutdown_tx: Some(shutdown_tx),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Returns an authenticated localhost streaming URL for `item_id`.
    pub fn stream_url(&self, item_id: &str, mime_type: &str) -> String {
        if let Ok(mut map) = self.state.mime_types.write() {
            map.insert(item_id.to_string(), mime_type.to_string());
        }
        format!(
            "http://127.0.0.1:{}/stream/{}/{}",
            self.port, self.state.token, item_id
        )
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for VaultStreamServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_safe_item_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn empty_response(status: StatusCode) -> Response<BoxBody<Bytes, std::io::Error>> {
    Response::builder()
        .status(status)
        .header(CACHE_CONTROL, "no-store")
        .body(Full::new(Bytes::new()).map_err(|never| match never {}).boxed())
        .unwrap()
}

fn parse_byte_range(header_val: &str, total: u64) -> Option<(u64, u64)> {
    let rest = header_val.strip_prefix("bytes=")?;
    let (start_s, end_s) = rest.split_once('-')?;
    if total == 0 {
        return None;
    }
    if start_s.is_empty() {
        let suffix: u64 = end_s.trim().parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = start_s.trim().parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.trim().is_empty() {
        total - 1
    } else {
        end_s.trim().parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

async fn handle_request(
    req: Request<Incoming>,
    state: StreamState,
) -> Response<BoxBody<Bytes, std::io::Error>> {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return empty_response(StatusCode::METHOD_NOT_ALLOWED);
    }

    let path = req.uri().path();
    let Some(rest) = path.strip_prefix("/stream/") else {
        return empty_response(StatusCode::NOT_FOUND);
    };
    let Some((token, item_id)) = rest.split_once('/') else {
        return empty_response(StatusCode::NOT_FOUND);
    };
    if !constant_time_eq(token.as_bytes(), state.token.as_bytes()) {
        return empty_response(StatusCode::FORBIDDEN);
    }
    if !is_safe_item_id(item_id) {
        return empty_response(StatusCode::BAD_REQUEST);
    }

    let file_path = state.items_dir.join(format!("{item_id}.bfv"));
    let master_key = *state.master_key;
    let open_res = tokio::task::spawn_blocking(move || Bfv1Reader::open(&file_path, &master_key))
        .await;
    let reader = match open_res {
        Ok(Ok(r)) => r,
        _ => return empty_response(StatusCode::NOT_FOUND),
    };

    let total_size = reader.plaintext_size();
    let mime = state
        .mime_types
        .read()
        .ok()
        .and_then(|m| m.get(item_id).cloned())
        .unwrap_or_else(|| "application/octet-stream".to_string());

    let range_header = req
        .headers()
        .get(RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let (status, start, end) = if let Some(rh) = range_header {
        match parse_byte_range(&rh, total_size) {
            Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, e),
            None => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(CONTENT_RANGE, format!("bytes */{total_size}"))
                    .header(CACHE_CONTROL, "no-store")
                    .body(Full::new(Bytes::new()).map_err(|never| match never {}).boxed())
                    .unwrap();
            }
        }
    } else if total_size == 0 {
        return Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, mime)
            .header(CONTENT_LENGTH, "0")
            .header(ACCEPT_RANGES, "bytes")
            .header(CACHE_CONTROL, "no-store")
            .body(Full::new(Bytes::new()).map_err(|never| match never {}).boxed())
            .unwrap();
    } else {
        (StatusCode::OK, 0, total_size - 1)
    };

    let content_length = end - start + 1;
    let mut builder = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime)
        .header(CONTENT_LENGTH, content_length.to_string())
        .header(ACCEPT_RANGES, "bytes")
        .header(CACHE_CONTROL, "no-store");

    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(CONTENT_RANGE, format!("bytes {start}-{end}/{total_size}"));
    }

    if req.method() == Method::HEAD {
        return builder
            .body(Full::new(Bytes::new()).map_err(|never| match never {}).boxed())
            .unwrap();
    }

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(4);
    tokio::task::spawn_blocking(move || {
        let mut reader = reader;
        let mut pos = start;
        while pos <= end {
            let remaining = (end - pos + 1) as usize;
            let to_read = remaining.min(STREAM_CHUNK_BYTES);
            match reader.read_range(pos, to_read) {
                Ok(buf) => {
                    if buf.is_empty() {
                        break;
                    }
                    pos += buf.len() as u64;
                    if tx.blocking_send(Ok(Frame::data(Bytes::from(buf)))).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        e.to_string(),
                    )));
                    break;
                }
            }
        }
    });

    let body = StreamBody::new(tokio_stream::wrappers::ReceiverStream::new(rx)).boxed();
    builder.body(body).unwrap()
}
