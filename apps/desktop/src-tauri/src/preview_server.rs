use std::collections::HashMap;
use std::fs;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use base64::Engine as _;
use frameline_core::Project;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::preview::encode_rgba_to_png_bytes;
use crate::state::{AppState, ExportStartOpts, RecordStartOpts};

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Deserialize)]
struct OpenBundleRequest {
    path: String,
}

#[derive(Debug, Deserialize)]
struct DeleteRecordingRequest {
    path: String,
}

#[derive(Debug, Default, Deserialize)]
struct ClipboardCopyRequest {
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ResetTokensRequest {
    #[serde(default, alias = "monitorId")]
    monitor_id: Option<String>,
}

struct ParsedRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    body: Vec<u8>,
    keep_alive: bool,
}

struct HttpResponse {
    status_code: u16,
    status_text: &'static str,
    content_type: &'static str,
    extra_headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn json_ok<T: serde::Serialize>(value: &T) -> Self {
        match serde_json::to_vec(value) {
            Ok(body) => Self {
                status_code: 200,
                status_text: "OK",
                content_type: "application/json",
                extra_headers: vec![("Cache-Control".to_owned(), "no-store".to_owned())],
                body,
            },
            Err(err) => Self::json_error(500, "Internal Server Error", &err.to_string()),
        }
    }

    fn json_error(status_code: u16, status_text: &'static str, message: &str) -> Self {
        let body = serde_json::to_vec(&serde_json::json!({ "error": message }))
            .unwrap_or_else(|_| b"{\"error\":\"serialization failure\"}".to_vec());
        Self {
            status_code,
            status_text,
            content_type: "application/json",
            extra_headers: vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            body,
        }
    }

    fn no_content() -> Self {
        Self {
            status_code: 204,
            status_text: "No Content",
            content_type: "text/plain",
            extra_headers: vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            body: Vec::new(),
        }
    }

    async fn write_to(&self, stream: &mut TcpStream, keep_alive: bool) -> Result<()> {
        let conn_hdr = if keep_alive { "keep-alive" } else { "close" };
        let mut head = format!(
            "HTTP/1.1 {} {}\r\n\
             Content-Type: {}\r\n\
             Content-Length: {}\r\n\
             Connection: {}\r\n\
             Access-Control-Allow-Origin: *\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
             Access-Control-Allow-Headers: Content-Type, Accept\r\n\
             Access-Control-Expose-Headers: X-Frameline-Width, X-Frameline-Height, X-Frameline-Render-Ms, X-Frameline-Src-Ms, X-Frameline-Seq\r\n",
            self.status_code,
            self.status_text,
            self.content_type,
            self.body.len(),
            conn_hdr
        );
        for (k, v) in &self.extra_headers {
            head.push_str(k);
            head.push_str(": ");
            head.push_str(v);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");

        // Stream headers and body directly with zero intermediate 2 MB body allocation/memcpy.
        let head_bytes = head.as_bytes();
        let mut head_off = 0_usize;
        let mut body_off = 0_usize;
        while head_off < head_bytes.len() || body_off < self.body.len() {
            let n = if head_off < head_bytes.len() && body_off < self.body.len() {
                let bufs = [
                    std::io::IoSlice::new(&head_bytes[head_off..]),
                    std::io::IoSlice::new(&self.body[body_off..]),
                ];
                stream.write_vectored(&bufs).await?
            } else if head_off < head_bytes.len() {
                stream.write(&head_bytes[head_off..]).await?
            } else {
                stream.write(&self.body[body_off..]).await?
            };
            if n == 0 {
                return Err(anyhow::anyhow!("preview server socket closed during write"));
            }
            let head_rem = head_bytes.len() - head_off;
            if n <= head_rem {
                head_off += n;
            } else {
                head_off = head_bytes.len();
                body_off += n - head_rem;
            }
        }
        Ok(())
    }
}

/// Resolves the desired bind port from `FRAMELINE_PREVIEW_PORT`, falling back to `default_port`.
pub fn resolve_bind_port(default_port: u16) -> u16 {
    std::env::var("FRAMELINE_PREVIEW_PORT")
        .ok()
        .and_then(|raw| raw.trim().parse::<u16>().ok())
        .unwrap_or(default_port)
}

/// Starts the local HTTP/1.1 + CORS binary preview and Studio API server on `127.0.0.1:<bind_port>`.
/// Returns the bound `SocketAddr` and the background Tokio server task handle.
pub async fn start_preview_server(
    state: Arc<AppState>,
    bind_port: u16,
) -> Result<(SocketAddr, JoinHandle<()>)> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, bind_port));
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("failed binding local preview server on {addr}"))?;
    let local_addr = listener.local_addr()?;
    let url = format!("http://{local_addr}");
    state.set_preview_server_url(url.clone());

    info!(url = %url, "Frameline local preview & API server listening");

    let handle = tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, peer)) => {
                    let _ = stream.set_nodelay(true);
                    let app = Arc::clone(&state);
                    tokio::spawn(async move {
                        if let Err(err) = handle_connection(stream, app).await {
                            debug!(peer = %peer, error = %err, "preview server connection closed");
                        }
                    });
                }
                Err(err) => {
                    warn!(error = %err, "preview server accept error");
                }
            }
        }
    });

    Ok((local_addr, handle))
}

async fn handle_connection(mut stream: TcpStream, state: Arc<AppState>) -> Result<()> {
    let mut read_buf = Vec::<u8>::with_capacity(8192);
    let mut temp = [0_u8; 8192];

    loop {
        let Some(req) = read_next_request(&mut stream, &mut read_buf, &mut temp).await? else {
            return Ok(());
        };
        let keep_alive = req.keep_alive;
        let response = dispatch_request(&state, req).await;
        response.write_to(&mut stream, keep_alive).await?;
        stream.flush().await?;
        if !keep_alive {
            return Ok(());
        }
    }
}

async fn read_next_request(
    stream: &mut TcpStream,
    buf: &mut Vec<u8>,
    temp: &mut [u8],
) -> Result<Option<ParsedRequest>> {
    let header_end = loop {
        if let Some(pos) = find_header_end(buf) {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(anyhow::anyhow!("HTTP headers exceeded maximum size"));
        }
        let n = stream.read(temp).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&temp[..n]);
    };

    let header_str = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = header_str.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing HTTP request line"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing HTTP method"))?
        .to_ascii_uppercase();
    let raw_target = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing HTTP target"))?;
    let version = parts.next().unwrap_or("HTTP/1.1");

    let mut content_length: usize = 0;
    let mut connection_header = String::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let lower = name.trim().to_ascii_lowercase();
            let val = value.trim();
            if lower == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if lower == "connection" {
                connection_header = val.to_ascii_lowercase();
            }
        }
    }

    if content_length > MAX_BODY_BYTES {
        return Err(anyhow::anyhow!("HTTP body exceeded maximum allowed size"));
    }

    let body_start = header_end + 4;
    let total_needed = body_start + content_length;
    while buf.len() < total_needed {
        let n = stream.read(temp).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&temp[..n]);
    }

    let body = buf[body_start..total_needed].to_vec();
    buf.drain(0..total_needed);

    let (path, query) = parse_target(raw_target);
    let keep_alive = if connection_header.contains("close") {
        false
    } else if connection_header.contains("keep-alive") {
        true
    } else {
        version == "HTTP/1.1"
    };

    Ok(Some(ParsedRequest {
        method,
        path,
        query,
        body,
        keep_alive,
    }))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_target(raw: &str) -> (String, HashMap<String, String>) {
    let mut query = HashMap::new();
    let (path_part, query_part) = match raw.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (raw, None),
    };
    if let Some(qs) = query_part {
        for pair in qs.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            query.insert(percent_decode(k), percent_decode(v));
        }
    }
    (path_part.to_owned(), query)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

async fn dispatch_request(state: &Arc<AppState>, req: ParsedRequest) -> HttpResponse {
    if req.method == "OPTIONS" {
        return HttpResponse::no_content();
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/health") => HttpResponse::json_ok(&serde_json::json!({
            "ok": true,
            "service": "frameline-preview",
            "version": env!("CARGO_PKG_VERSION"),
        })),

        ("GET", "/frame") => {
            let t_ms = req
                .query
                .get("t_ms")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let req_w = req.query.get("w").and_then(|s| s.parse::<u32>().ok());
            let req_h = req.query.get("h").and_then(|s| s.parse::<u32>().ok());
            let app = Arc::clone(state);
            match tokio::task::spawn_blocking(move || app.render_preview_frame(t_ms, req_w, req_h))
                .await
            {
                Ok(Ok(frame)) => HttpResponse {
                    status_code: 200,
                    status_text: "OK",
                    content_type: "application/octet-stream",
                    extra_headers: vec![
                        ("Cache-Control".to_owned(), "no-store".to_owned()),
                        ("X-Frameline-Width".to_owned(), frame.width.to_string()),
                        ("X-Frameline-Height".to_owned(), frame.height.to_string()),
                        (
                            "X-Frameline-Render-Ms".to_owned(),
                            format!("{:.2}", frame.render_ms),
                        ),
                        ("X-Frameline-Src-Ms".to_owned(), frame.src_t_ms.to_string()),
                    ],
                    body: frame.rgba,
                },
                Ok(Err(err)) => {
                    HttpResponse::json_error(500, "Internal Server Error", &err.to_string())
                }
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("render task join failed: {err}"),
                ),
            }
        }

        ("GET", "/frame.png") => {
            let t_ms = req
                .query
                .get("t_ms")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let req_w = req.query.get("w").and_then(|s| s.parse::<u32>().ok());
            let req_h = req.query.get("h").and_then(|s| s.parse::<u32>().ok());
            let app = Arc::clone(state);
            let rendered = tokio::task::spawn_blocking(move || {
                let frame = app.render_preview_frame(t_ms, req_w, req_h)?;
                let png = encode_rgba_to_png_bytes(frame.width, frame.height, &frame.rgba)?;
                Ok::<_, anyhow::Error>((frame.width, frame.height, frame.render_ms, frame.src_t_ms, png))
            })
            .await;

            match rendered {
                Ok(Ok((w, h, render_ms, src_ms, png_bytes))) => {
                    if req.query.get("format").map(String::as_str) == Some("data_url") {
                        let encoded = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
                        return HttpResponse::json_ok(&serde_json::json!({
                            "width": w,
                            "height": h,
                            "render_ms": render_ms,
                            "src_ms": src_ms,
                            "data_url": format!("data:image/png;base64,{encoded}"),
                        }));
                    }
                    HttpResponse {
                        status_code: 200,
                        status_text: "OK",
                        content_type: "image/png",
                        extra_headers: vec![
                            ("Cache-Control".to_owned(), "no-store".to_owned()),
                            ("X-Frameline-Width".to_owned(), w.to_string()),
                            ("X-Frameline-Height".to_owned(), h.to_string()),
                            ("X-Frameline-Render-Ms".to_owned(), format!("{render_ms:.2}")),
                            ("X-Frameline-Src-Ms".to_owned(), src_ms.to_string()),
                        ],
                        body: png_bytes,
                    }
                }
                Ok(Err(err)) => {
                    HttpResponse::json_error(500, "Internal Server Error", &err.to_string())
                }
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("PNG render task join failed: {err}"),
                ),
            }
        }

        ("GET", "/api/state") => {
            let app = Arc::clone(state);
            match tokio::task::spawn_blocking(move || app.state_dto()).await {
                Ok(Ok(dto)) => HttpResponse::json_ok(&dto),
                Ok(Err(err)) => {
                    HttpResponse::json_error(500, "Internal Server Error", &err.to_string())
                }
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("state task join failed: {err}"),
                ),
            }
        }

        ("GET", "/api/recordings") => {
            let app = Arc::clone(state);
            match tokio::task::spawn_blocking(move || app.list_recordings()).await {
                Ok(Ok(recordings)) => HttpResponse::json_ok(&recordings),
                Ok(Err(err)) => {
                    HttpResponse::json_error(500, "Internal Server Error", &err.to_string())
                }
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("list recordings task join failed: {err}"),
                ),
            }
        }

        ("POST", "/api/recordings/delete") => {
            match serde_json::from_slice::<DeleteRecordingRequest>(&req.body) {
                Ok(payload) => {
                    let app = Arc::clone(state);
                    let path = PathBuf::from(payload.path);
                    match tokio::task::spawn_blocking(move || app.delete_recording(&path)).await {
                        Ok(Ok(dto)) => HttpResponse::json_ok(&dto),
                        Ok(Err(err)) => {
                            HttpResponse::json_error(400, "Bad Request", &err.to_string())
                        }
                        Err(err) => HttpResponse::json_error(
                            500,
                            "Internal Server Error",
                            &format!("delete recording task join failed: {err}"),
                        ),
                    }
                }
                Err(err) => HttpResponse::json_error(
                    400,
                    "Bad Request",
                    &format!("invalid delete recording JSON: {err}"),
                ),
            }
        }

        ("GET", "/api/live-preview") => match state.latest_live_preview() {
            Some(frame) => HttpResponse {
                status_code: 200,
                status_text: "OK",
                content_type: "application/octet-stream",
                extra_headers: vec![
                    ("Cache-Control".to_owned(), "no-store".to_owned()),
                    ("X-Frameline-Width".to_owned(), frame.width.to_string()),
                    ("X-Frameline-Height".to_owned(), frame.height.to_string()),
                    ("X-Frameline-Seq".to_owned(), frame.seq.to_string()),
                ],
                body: frame.rgba,
            },
            None => HttpResponse::no_content(),
        },

        ("GET", "/api/monitor-preview") => {
            let monitor = sanitize_monitor_name(req.query.get("monitor").map(String::as_str));
            match tokio::task::spawn_blocking(move || capture_monitor_preview_png(monitor.as_deref()))
                .await
            {
                Ok(Some(png_bytes)) => HttpResponse {
                    status_code: 200,
                    status_text: "OK",
                    content_type: "image/png",
                    extra_headers: vec![("Cache-Control".to_owned(), "no-store".to_owned())],
                    body: png_bytes,
                },
                Ok(None) | Err(_) => HttpResponse::no_content(),
            }
        }

        ("GET", "/api/thumbnail") => {
            let Some(raw_path) = req
                .query
                .get("path")
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
            else {
                return HttpResponse::json_error(
                    400,
                    "Bad Request",
                    "missing required query parameter: path",
                );
            };
            let bundle_path = PathBuf::from(raw_path);
            match tokio::task::spawn_blocking(move || load_or_generate_thumbnail_png(&bundle_path))
                .await
            {
                Ok(Ok(png_bytes)) => HttpResponse {
                    status_code: 200,
                    status_text: "OK",
                    content_type: "image/png",
                    extra_headers: vec![("Cache-Control".to_owned(), "private, max-age=300".to_owned())],
                    body: png_bytes,
                },
                Ok(Err(ThumbnailError::BadRequest(msg))) => {
                    HttpResponse::json_error(400, "Bad Request", &msg)
                }
                Ok(Err(ThumbnailError::NotFound(msg))) => {
                    HttpResponse::json_error(404, "Not Found", &msg)
                }
                Ok(Err(ThumbnailError::Failed(msg))) => {
                    HttpResponse::json_error(500, "Internal Server Error", &msg)
                }
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("thumbnail task join failed: {err}"),
                ),
            }
        }

        ("GET", "/api/filmstrip") => {
            let Some(raw_path) = req
                .query
                .get("path")
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
            else {
                return HttpResponse::json_error(
                    400,
                    "Bad Request",
                    "missing required query parameter: path",
                );
            };
            let bundle_path = PathBuf::from(raw_path);
            match tokio::task::spawn_blocking(move || load_or_generate_filmstrip_jpg(&bundle_path))
                .await
            {
                Ok(Ok(jpg_bytes)) => HttpResponse {
                    status_code: 200,
                    status_text: "OK",
                    content_type: "image/jpeg",
                    extra_headers: vec![("Cache-Control".to_owned(), "private, max-age=300".to_owned())],
                    body: jpg_bytes,
                },
                Ok(Err(ThumbnailError::BadRequest(msg))) => {
                    HttpResponse::json_error(400, "Bad Request", &msg)
                }
                Ok(Err(ThumbnailError::NotFound(msg))) => {
                    HttpResponse::json_error(404, "Not Found", &msg)
                }
                Ok(Err(ThumbnailError::Failed(msg))) => {
                    HttpResponse::json_error(500, "Internal Server Error", &msg)
                }
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("filmstrip task join failed: {err}"),
                ),
            }
        }

        ("POST", "/api/project") => match serde_json::from_slice::<Project>(&req.body) {
            Ok(project) => match state.update_project(project) {
                Ok(dto) => HttpResponse::json_ok(&dto),
                Err(err) => {
                    HttpResponse::json_error(500, "Internal Server Error", &err.to_string())
                }
            },
            Err(err) => {
                HttpResponse::json_error(400, "Bad Request", &format!("invalid Project JSON: {err}"))
            }
        },

        ("POST", "/api/project/open") => {
            match serde_json::from_slice::<OpenBundleRequest>(&req.body) {
                Ok(payload) => {
                    let app = Arc::clone(state);
                    let path = PathBuf::from(payload.path);
                    match tokio::task::spawn_blocking(move || app.open_project_bundle(&path)).await {
                        Ok(Ok(dto)) => HttpResponse::json_ok(&dto),
                        Ok(Err(err)) => {
                            HttpResponse::json_error(400, "Bad Request", &err.to_string())
                        }
                        Err(err) => HttpResponse::json_error(
                            500,
                            "Internal Server Error",
                            &format!("open task join failed: {err}"),
                        ),
                    }
                }
                Err(err) => HttpResponse::json_error(
                    400,
                    "Bad Request",
                    &format!("invalid open request JSON: {err}"),
                ),
            }
        }

        ("POST", "/api/undo") => match state.undo_project() {
            Ok(dto) => HttpResponse::json_ok(&dto),
            Err(err) => HttpResponse::json_error(500, "Internal Server Error", &err.to_string()),
        },

        ("POST", "/api/redo") => match state.redo_project() {
            Ok(dto) => HttpResponse::json_ok(&dto),
            Err(err) => HttpResponse::json_error(500, "Internal Server Error", &err.to_string()),
        },

        ("POST", "/api/auto-zoom") => match state.regenerate_auto_zoom() {
            Ok(dto) => HttpResponse::json_ok(&dto),
            Err(err) => HttpResponse::json_error(500, "Internal Server Error", &err.to_string()),
        },

        ("POST", "/api/export") => {
            let opts: ExportStartOpts = if req.body.is_empty() {
                ExportStartOpts::default()
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        return HttpResponse::json_error(
                            400,
                            "Bad Request",
                            &format!("invalid ExportStartOpts JSON: {err}"),
                        );
                    }
                }
            };
            match state.start_export(opts) {
                Ok(progress) => HttpResponse::json_ok(&progress),
                Err(err) => HttpResponse::json_error(409, "Conflict", &err.to_string()),
            }
        }

        ("GET", "/api/export/progress") => HttpResponse::json_ok(&state.get_export_progress()),

        ("POST", "/api/export/cancel") => match state.cancel_export() {
            Ok(progress) => HttpResponse::json_ok(&progress),
            Err(err) => HttpResponse::json_error(500, "Internal Server Error", &err.to_string()),
        },

        ("POST", "/api/record/start") => {
            let opts: RecordStartOpts = if req.body.is_empty() {
                RecordStartOpts::default()
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        return HttpResponse::json_error(
                            400,
                            "Bad Request",
                            &format!("invalid RecordStartOpts JSON: {err}"),
                        );
                    }
                }
            };
            match state.start_recording(opts) {
                Ok(dto) => HttpResponse::json_ok(&dto),
                Err(err) => HttpResponse::json_error(409, "Conflict", &err.to_string()),
            }
        }

        ("POST", "/api/record/stop") => {
            let app = Arc::clone(state);
            match tokio::task::spawn_blocking(move || app.stop_recording()).await {
                Ok(Ok(dto)) => HttpResponse::json_ok(&dto),
                Ok(Err(err)) => {
                    HttpResponse::json_error(500, "Internal Server Error", &err.to_string())
                }
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("record stop task join failed: {err}"),
                ),
            }
        }

        ("POST", "/api/record/reset-tokens") => {
            let payload: ResetTokensRequest = if req.body.is_empty() {
                ResetTokensRequest::default()
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        return HttpResponse::json_error(
                            400,
                            "Bad Request",
                            &format!("invalid reset tokens JSON: {err}"),
                        );
                    }
                }
            };
            let app = Arc::clone(state);
            match tokio::task::spawn_blocking(move || app.reset_monitor_token(payload.monitor_id))
                .await
            {
                Ok(Ok(dto)) => HttpResponse::json_ok(&dto),
                Ok(Err(err)) => {
                    HttpResponse::json_error(500, "Internal Server Error", &err.to_string())
                }
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("reset tokens task join failed: {err}"),
                ),
            }
        }

        ("POST", "/api/clipboard/copy") => {
            let req_payload: ClipboardCopyRequest = if req.body.is_empty() {
                ClipboardCopyRequest::default()
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        return HttpResponse::json_error(
                            400,
                            "Bad Request",
                            &format!("invalid clipboard copy JSON: {err}"),
                        );
                    }
                }
            };
            let app = Arc::clone(state);
            match tokio::task::spawn_blocking(move || {
                app.copy_export_to_clipboard(req_payload.path)
            })
            .await
            {
                Ok(Ok(copied_path)) => {
                    HttpResponse::json_ok(&serde_json::json!({ "copied_path": copied_path }))
                }
                Ok(Err(err)) => HttpResponse::json_error(400, "Bad Request", &err.to_string()),
                Err(err) => HttpResponse::json_error(
                    500,
                    "Internal Server Error",
                    &format!("clipboard task join failed: {err}"),
                ),
            }
        }

        _ => HttpResponse::json_error(
            404,
            "Not Found",
            &format!("unknown endpoint: {} {}", req.method, req.path),
        ),
    }
}

pub(crate) fn sanitize_monitor_name(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    if trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

fn capture_monitor_preview_png(monitor: Option<&str>) -> Option<Vec<u8>> {
    #[cfg(target_os = "linux")]
    {
        let mut cmd = Command::new("grim");
        if let Some(mon) = monitor {
            cmd.args(["-o", mon]);
        }
        let output = cmd
            .args(["-t", "png", "-s", "0.35", "-"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;

        if output.status.success()
            && output.stdout.len() >= 8
            && &output.stdout[..8] == b"\x89PNG\r\n\x1a\n"
        {
            Some(output.stdout)
        } else {
            None
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = monitor;
        None
    }
}

enum ThumbnailError {
    BadRequest(String),
    NotFound(String),
    Failed(String),
}

fn validate_bundle_mkv(bundle_path: &Path) -> std::result::Result<(PathBuf, PathBuf), ThumbnailError> {
    if bundle_path.extension().and_then(|e| e.to_str()) != Some("frameline") {
        return Err(ThumbnailError::BadRequest(
            "bundle path must end with .frameline".to_owned(),
        ));
    }

    let canonical = fs::canonicalize(bundle_path).map_err(|_| {
        ThumbnailError::NotFound(format!("bundle not found: {}", bundle_path.display()))
    })?;
    if !canonical.is_dir()
        || canonical.extension().and_then(|e| e.to_str()) != Some("frameline")
    {
        return Err(ThumbnailError::BadRequest(
            "bundle path must be an existing .frameline directory".to_owned(),
        ));
    }

    let mkv_path = canonical.join("media").join("screen.mkv");
    let mkv_valid = fs::metadata(&mkv_path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false);
    if !mkv_valid {
        return Err(ThumbnailError::NotFound(format!(
            "bundle is missing media/screen.mkv: {}",
            canonical.display()
        )));
    }

    Ok((canonical, mkv_path))
}

fn load_or_generate_thumbnail_png(bundle_path: &Path) -> std::result::Result<Vec<u8>, ThumbnailError> {
    let (canonical, mkv_path) = validate_bundle_mkv(bundle_path)?;

    let thumb_dir = canonical.join("cache").join("thumbnails");
    let cover_path = thumb_dir.join("cover.png");
    if let Ok(bytes) = fs::read(&cover_path)
        && bytes.len() >= 8
        && &bytes[..8] == b"\x89PNG\r\n\x1a\n"
    {
        return Ok(bytes);
    }

    fs::create_dir_all(&thumb_dir).map_err(|e| {
        ThumbnailError::Failed(format!(
            "failed creating thumbnail cache directory {}: {e}",
            thumb_dir.display()
        ))
    })?;

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = thumb_dir.join(format!("cover.{nonce}.tmp.png"));

    let generated = run_ffmpeg_thumbnail(&mkv_path, &tmp_path, "0.2")
        || run_ffmpeg_thumbnail(&mkv_path, &tmp_path, "0");

    if !generated {
        let _ = fs::remove_file(&tmp_path);
        return Err(ThumbnailError::Failed(format!(
            "failed generating PNG cover thumbnail for {}",
            mkv_path.display()
        )));
    }

    if let Err(err) = fs::rename(&tmp_path, &cover_path) {
        // If another concurrent request already wrote cover.png, fall back to reading tmp_path.
        let bytes = fs::read(&tmp_path).or_else(|_| fs::read(&cover_path));
        let _ = fs::remove_file(&tmp_path);
        return bytes.map_err(|read_err| {
            ThumbnailError::Failed(format!(
                "failed finalizing thumbnail {} (rename: {err}, read: {read_err})",
                cover_path.display()
            ))
        });
    }

    fs::read(&cover_path).map_err(|e| {
        ThumbnailError::Failed(format!(
            "failed reading generated thumbnail {}: {e}",
            cover_path.display()
        ))
    })
}

fn is_valid_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF
}

fn load_or_generate_filmstrip_jpg(bundle_path: &Path) -> std::result::Result<Vec<u8>, ThumbnailError> {
    let (canonical, mkv_path) = validate_bundle_mkv(bundle_path)?;

    let thumb_dir = canonical.join("cache").join("thumbnails");
    let filmstrip_path = thumb_dir.join("filmstrip.jpg");
    if let Ok(bytes) = fs::read(&filmstrip_path)
        && is_valid_jpeg(&bytes)
    {
        return Ok(bytes);
    }

    fs::create_dir_all(&thumb_dir).map_err(|e| {
        ThumbnailError::Failed(format!(
            "failed creating thumbnail cache directory {}: {e}",
            thumb_dir.display()
        ))
    })?;

    let duration_sec = frameline_encode::probe_media(&mkv_path)
        .ok()
        .map(|p| p.duration_sec)
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(1.0);
    let d_clamped = duration_sec.clamp(0.2, 86_400.0);

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = thumb_dir.join(format!("filmstrip.{nonce}.tmp.jpg"));

    if !run_ffmpeg_filmstrip(&mkv_path, &tmp_path, d_clamped) {
        let _ = fs::remove_file(&tmp_path);
        return Err(ThumbnailError::Failed(format!(
            "failed generating JPEG filmstrip sprite for {}",
            mkv_path.display()
        )));
    }

    if let Err(err) = fs::rename(&tmp_path, &filmstrip_path) {
        let bytes = fs::read(&tmp_path).or_else(|_| fs::read(&filmstrip_path));
        let _ = fs::remove_file(&tmp_path);
        return bytes.map_err(|read_err| {
            ThumbnailError::Failed(format!(
                "failed finalizing filmstrip {} (rename: {err}, read: {read_err})",
                filmstrip_path.display()
            ))
        });
    }

    let bytes = fs::read(&filmstrip_path).map_err(|e| {
        ThumbnailError::Failed(format!(
            "failed reading generated filmstrip {}: {e}",
            filmstrip_path.display()
        ))
    })?;
    if !is_valid_jpeg(&bytes) {
        return Err(ThumbnailError::Failed(format!(
            "generated filmstrip is not a valid JPEG: {}",
            filmstrip_path.display()
        )));
    }
    Ok(bytes)
}

fn run_ffmpeg_filmstrip(mkv_path: &Path, out_path: &Path, duration_clamped_sec: f64) -> bool {
    let _ = fs::remove_file(out_path);
    let vf = format!(
        "fps=10/{duration_clamped_sec:.3},scale=160:90:force_original_aspect_ratio=increase,crop=160:90,tile=10x1"
    );
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-nostdin", "-y", "-i"])
        .arg(mkv_path)
        .args(["-vf", &vf, "-frames:v", "1", "-q:v", "4"])
        .arg(out_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    matches!(status, Ok(s) if s.success())
        && fs::read(out_path).map(|b| is_valid_jpeg(&b)).unwrap_or(false)
}

fn run_ffmpeg_thumbnail(mkv_path: &Path, out_path: &Path, seek_sec: &str) -> bool {
    let _ = fs::remove_file(out_path);
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-v",
            "error",
            "-nostdin",
            "-y",
            "-ss",
            seek_sec,
            "-i",
        ])
        .arg(mkv_path)
        .args(["-frames:v", "1", "-vf", "scale=320:-2"])
        .arg(out_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    matches!(status, Ok(s) if s.success())
        && fs::metadata(out_path)
            .map(|m| m.is_file() && m.len() >= 8)
            .unwrap_or(false)
}
