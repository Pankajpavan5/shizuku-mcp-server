//! Device-side execution (PROTOCOL §4). All policy in Rust.
//!
//! run: `/system/bin/sh -c <command>`, cwd /data/local/tmp, separate
//! stdout/stderr, first 65536 bytes each, truncated when byte 65537 exists,
//! non-zero exit normal, timeout kill best-effort + COMMAND_TIMEOUT +
//! outcome_unknown=true + exit_code=null + partial output kept.
//! screenshot: `screencap -p`, PNG, downscale longest side 1920->1280->800 to
//! fit 1 MiB, never stored.

use crate::protocol::*;
use crate::shizuku;
use base64::Engine;

const SH_CMD: &str = "/system/bin/sh";
const CWD: &str = "/data/local/tmp";

/// Construct an error response payload.
pub fn err_payload(request_id: &str, code: &str, message: &str) -> ResponsePayload {
    ResponsePayload {
        request_id: request_id.to_string(),
        ok: false,
        result: None,
        error: Some(RespError { code: code.to_string(), message: message.to_string() }),
    }
}

fn ok_payload(request_id: &str, result: serde_json::Value) -> ResponsePayload {
    ResponsePayload {
        request_id: request_id.to_string(),
        ok: true,
        result: Some(result),
        error: None,
    }
}

/// Check Shizuku availability + permission. Maps to error codes.
fn ensure_shizuku(request_id: &str) -> Result<(), ResponsePayload> {
    if !shizuku::is_available() {
        return Err(err_payload(request_id, err::SHIZUKU_UNAVAILABLE, "Shizuku not running"));
    }
    if !shizuku::has_permission() {
        return Err(err_payload(request_id, err::SHIZUKU_DENIED, "Shizuku permission not granted"));
    }
    Ok(())
}

// --- run ------------------------------------------------------------------

pub fn run(device_id: &str, req: &RequestPayload) -> ResponsePayload {
    let request_id = req.request_id.as_str();

    let command = match req.command.as_deref() {
        Some(c) => c,
        None => return err_payload(request_id, err::INVALID_ARGUMENT, "missing command"),
    };

    // command UTF-8 string, max 65536 bytes.
    if command.is_empty() {
        return err_payload(request_id, err::INVALID_ARGUMENT, "empty command");
    }
    if command.as_bytes().len() > RUN_CMD_MAX_BYTES {
        return err_payload(request_id, err::INVALID_ARGUMENT, "command exceeds 65536 bytes");
    }

    // timeout_ms 1000..120000 (default 30000).
    let timeout_ms = req.timeout_ms.unwrap_or(30_000);
    if timeout_ms < RUN_TIMEOUT_MIN_MS || timeout_ms > RUN_TIMEOUT_MAX_MS {
        return err_payload(
            request_id,
            err::INVALID_ARGUMENT,
            "timeout_ms out of range 1000..120000",
        );
    }

    if let Err(e) = ensure_shizuku(request_id) {
        return e;
    }

    let started = std::time::Instant::now();
    let cmd = vec![SH_CMD.to_string(), "-c".to_string(), command.to_string()];
    let raw = shizuku::exec_json(&cmd, &[], CWD, timeout_ms, OUTPUT_CAP, OUTPUT_CAP);
    let duration_ms = started.elapsed().as_millis() as i64;

    if !raw.started {
        let msg = raw.error.unwrap_or_else(|| "failed to start process".into());
        return err_payload(request_id, err::INTERNAL, &msg);
    }

    // Decode raw bytes (cap+1 may be present), then apply 65536 cap in Rust.
    let out_bytes = decode_b64(&raw.stdout_b64);
    let err_bytes = decode_b64(&raw.stderr_b64);
    let truncated_out = out_bytes.len() > OUTPUT_CAP;
    let truncated_err = err_bytes.len() > OUTPUT_CAP;

    let (stdout, lossy_out) = cap_lossy(&out_bytes, OUTPUT_CAP);
    let (stderr, lossy_err) = cap_lossy(&err_bytes, OUTPUT_CAP);

    if raw.timed_out {
        // COMMAND_TIMEOUT: partial output kept, exit_code=null, outcome_unknown.
        // We still return it as a response (ok=false, code COMMAND_TIMEOUT).
        let mut resp = err_payload(request_id, err::COMMAND_TIMEOUT, "command timed out");
        // Attach partial output under a result-like field is not in schema; keep
        // code + message. Partial output is preserved in `partial`.
        resp.result = None;
        let partial = RunResult {
            code: err::COMMAND_TIMEOUT.to_string(),
            device_id: device_id.to_string(),
            request_id: request_id.to_string(),
            stdout,
            stderr,
            exit_code: None,
            duration_ms,
            truncated: truncated_out || truncated_err,
            encoding_lossy: lossy_out || lossy_err,
            outcome_unknown: true,
        };
        // PROTOCOL error shape has no result on error; emit partial inside error
        // message-free `result` would break schema. Return ok=false + error,
        // but keep partial output in a `result` field for callers that want it.
        resp.result = Some(serde_json::to_value(partial).unwrap_or(serde_json::Value::Null));
        return resp;
    }

    let result = RunResult {
        code: "OK".to_string(),
        device_id: device_id.to_string(),
        request_id: request_id.to_string(),
        stdout,
        stderr,
        exit_code: Some(raw.exit_code),
        duration_ms,
        truncated: truncated_out || truncated_err,
        encoding_lossy: lossy_out || lossy_err,
        outcome_unknown: false,
    };

    ok_payload(request_id, serde_json::to_value(result).unwrap_or(serde_json::Value::Null))
}

// --- screenshot -----------------------------------------------------------

pub fn screenshot(device_id: &str, req: &RequestPayload) -> ResponsePayload {
    let request_id = req.request_id.as_str();

    if let Err(e) = ensure_shizuku(request_id) {
        return e;
    }

    // screenshot fixed timeout_ms 15000.
    let raw = shizuku::exec_json(
        &["screencap".to_string(), "-p".to_string()],
        &[],
        CWD,
        SCREENSHOT_TIMEOUT_MS,
        SCREENSHOT_RAW_CAP,
        65_536,
    );

    if !raw.started {
        let msg = raw.error.unwrap_or_else(|| "screencap failed to start".into());
        return err_payload(request_id, err::INTERNAL, &msg);
    }
    if raw.timed_out {
        return err_payload(request_id, err::COMMAND_TIMEOUT, "screencap timed out");
    }

    let png_in = decode_b64(&raw.stdout_b64);
    if png_in.is_empty() {
        return err_payload(request_id, err::INTERNAL, "screencap produced no output");
    }

    match downscale_png_to_fit(&png_in, SCREENSHOT_MAX_BYTES, &SCREENSHOT_SCALES) {
        Ok(out) => {
            let (width, height) = out.dims;
            let result = ScreenshotResult {
                code: "OK".to_string(),
                device_id: device_id.to_string(),
                request_id: request_id.to_string(),
                png_base64: base64::engine::general_purpose::STANDARD.encode(&out.png),
                width,
                height,
                bytes: out.png.len(),
            };
            ok_payload(request_id, serde_json::to_value(result).unwrap_or(serde_json::Value::Null))
        }
        Err(msg) => err_payload(request_id, err::INTERNAL, &msg),
    }
}

// --- helpers --------------------------------------------------------------

fn decode_b64(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(s.trim()).unwrap_or_default()
}

/// Truncate to cap bytes then lossy-UTF8. Returns (string, was_lossy).
fn cap_lossy(bytes: &[u8], cap: usize) -> (String, bool) {
    let slice = if bytes.len() > cap { &bytes[..cap] } else { bytes };
    match std::str::from_utf8(slice) {
        Ok(s) => (s.to_string(), false),
        Err(_) => (String::from_utf8_lossy(slice).into_owned(), true),
    }
}

pub struct PngOut {
    pub png: Vec<u8>,
    pub dims: (u32, u32),
}

/// Downscale longest side down the ladder (1920->1280->800) until encoded PNG
/// fits `max_bytes`. Original size tried first if it already fits the top of
/// the ladder. Never upscales.
pub fn downscale_png_to_fit(input: &[u8], max_bytes: usize, scales: &[u32]) -> Result<PngOut, String> {
    let img = image::load_from_memory(input).map_err(|e| format!("png decode: {e}"))?;
    let (w0, h0) = (img.width(), img.height());
    if w0 == 0 || h0 == 0 {
        return Err("empty image".into());
    }

    for &max_side in scales {
        let scaled = downscale_to(&img, max_side);
        let png = encode_png(&scaled)?;
        if png.len() <= max_bytes {
            return Ok(PngOut { png, dims: (scaled.width(), scaled.height()) });
        }
    }

    // Last resort: hardest downscale.
    let last = *scales.last().unwrap_or(&800);
    let scaled = downscale_to(&img, last);
    let png = encode_png(&scaled)?;
    if png.len() <= max_bytes {
        return Ok(PngOut { png, dims: (scaled.width(), scaled.height()) });
    }
    Err("screenshot cannot fit 1 MiB after downscale".into())
}

fn downscale_to(img: &image::DynamicImage, max_side: u32) -> image::DynamicImage {
    let (w, h) = (img.width(), img.height());
    let longest = w.max(h);
    if longest <= max_side {
        return img.clone();
    }
    let scale = max_side as f32 / longest as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    img.resize_exact(nw, nh, image::imageops::FilterType::Triangle)
}

fn encode_png(img: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).map_err(|e| format!("png encode: {e}"))?;
    Ok(buf.into_inner())
}

/// Dispatch a relay request to the right tool. One in-flight per device is
/// enforced by the caller.
pub fn handle_request(device_id: &str, payload: &RequestPayload) -> ResponsePayload {
    match payload.tool.as_str() {
        "run" => run(device_id, payload),
        "screenshot" => screenshot(device_id, payload),
        other => err_payload(&payload.request_id, err::INVALID_ARGUMENT, &format!("unknown tool: {other}")),
    }
}
