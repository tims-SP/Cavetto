//! Remote input is explicit. Never pass pasted URLs to a shell, mpv's
//! automatic playlist/network handlers, or a redirect-selected origin.
use super::err;
use serde_json::json;
use std::io::{Read, Seek, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;
use url::Url;

const VIDEO_LIMIT: u64 = 512 * 1024 * 1024;
pub const CAPTION_LIMIT: u64 = 512 * 1024;

pub enum Reply {
    Video(NamedTempFile, String),
    Caption(String),
    Devices(Vec<(String, String)>),
    Receiver(String, Option<(String, String)>),
}

fn transfer(
    mut input: impl Read,
    mut output: impl Write,
    mut remaining: u64,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut buffer = [0; 64 * 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Download cancelled".into());
        }
        let n = input
            .read(&mut buffer)
            .map_err(|_| "Download interrupted")?;
        if n == 0 {
            return Ok(());
        }
        remaining = remaining
            .checked_sub(n as u64)
            .ok_or("Download exceeds size limit")?;
        output.write_all(&buffer[..n]).map_err(err)?;
    }
}

pub fn fetch(input: String, caption: bool, cancel: &AtomicBool) -> Result<Reply, String> {
    let url = Url::parse(&input).map_err(|_| "Enter a direct HTTPS URL")?;
    let host = url.host_str().ok_or("Missing hostname")?.to_owned();
    let client = crate::remote::public_client(&url, Duration::from_secs(120))?;
    if cancel.load(Ordering::Acquire) {
        return Err("Download cancelled".into());
    }
    let response = client.get(url).send().map_err(|_| "Download failed")?;
    let limit = if caption { CAPTION_LIMIT } else { VIDEO_LIMIT };
    if response.status() != reqwest::StatusCode::OK
        || response.content_length().is_some_and(|n| n > limit)
    {
        return Err("Direct download refused or exceeds size limit".into());
    }
    if caption {
        let mut bytes = vec![];
        transfer(response, &mut bytes, limit, cancel)?;
        return Ok(Reply::Caption(captions(bytes)?));
    }
    let mut file = NamedTempFile::new().map_err(err)?;
    transfer(response, &mut file, limit, cancel)?;
    let mut header = [0; 12];
    file.rewind()
        .and_then(|_| file.read_exact(&mut header))
        .map_err(|_| "Empty or invalid video")?;
    if &header[4..8] != b"ftyp" && !header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return Err("Use a direct MP4, WebM or Matroska file".into());
    }
    Ok(Reply::Video(file, host))
}

pub fn captions(data: Vec<u8>) -> Result<String, String> {
    if data.len() > CAPTION_LIMIT as usize || data.contains(&0) {
        return Err("Use text subtitles up to 512 KiB".into());
    }
    let text = String::from_utf8(data).map_err(|_| "Use UTF-8 subtitles")?;
    if !text.contains("-->") {
        return Err("Expected SRT or WebVTT cues".into());
    }
    Ok(text)
}

/// Optional user-invoked mDNS discovery and receiver control. Never serve a
/// library file on the LAN. The receiver fetches a public MP4 independently.
pub fn cast(
    action: &'static str,
    device: String,
    url: String,
    cancel: &AtomicBool,
) -> Result<Reply, String> {
    if action != "scan" {
        let parsed = Url::parse(&url).map_err(|_| "Enter a direct HTTPS URL")?;
        crate::remote::public_endpoint(&parsed)?;
        if parsed.query().is_some() || !parsed.path().to_ascii_lowercase().ends_with(".mp4") {
            return Err("Cast accepts public .mp4 URLs without query parameters".into());
        }
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Cast cancelled".into());
    }
    let mut output = tempfile::tempfile().map_err(err)?;
    let mut job = crate::child_command("python3")
        .args(["-I", "-c", include_str!("cast.py")])
        .stdin(Stdio::piped())
        .stdout(output.try_clone().map_err(err)?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cast requires Python 3 and PyChromecast 14")?;
    let sent = write!(
        job.stdin.take().unwrap(),
        "{}",
        json!([action, device, url])
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = job.try_wait().map_err(err)? {
            break status;
        }
        if sent.is_err() || cancel.load(Ordering::Acquire) || Instant::now() > deadline {
            let _ = job.kill();
            let _ = job.wait();
            return Err(
                "Receiver unavailable or timed out. Check playback on the receiver.".into(),
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if status.code() == Some(12) {
        return Err("Install PyChromecast 14 for Cast support".into());
    }
    if !status.success() {
        return Err("Could not verify receiver or matching playback session".into());
    }
    output.rewind().map_err(err)?;
    let reader = output.take(65536);
    if action == "scan" {
        serde_json::from_reader(reader)
            .map(Reply::Devices)
            .map_err(err)
    } else {
        serde_json::from_reader(reader)
            .map(|info| Reply::Receiver(info, (action != "stop").then_some((device, url))))
            .map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn download_limits_and_cancellation_stop_writes() {
        let bytes = b"small";
        let mut saved = vec![];
        let flag = AtomicBool::new(false);
        assert!(transfer(&bytes[..], &mut saved, 4, &flag).is_err());
        flag.store(true, Ordering::Release);
        assert!(transfer(&bytes[..], &mut saved, 5, &flag).is_err());
        assert!(saved.is_empty());
    }
    #[test]
    fn rejects_non_caption_content() {
        assert!(captions(vec![b'x'; CAPTION_LIMIT as usize + 1]).is_err());
        assert!(captions(b"random".to_vec()).is_err());
        assert!(captions(b"WEBVTT\n\n00:00.000 --> 00:01.000\nCaption".to_vec()).is_ok());
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires HTTPS access to MDN and mpv"]
    fn public_video_loads_in_mpv_and_download_is_removed() {
        let reply = fetch(
            "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4".into(),
            false,
            &AtomicBool::new(false),
        )
        .unwrap();
        let Reply::Video(file, _) = reply else {
            panic!("expected a video")
        };
        let path = file.path().to_owned();
        let player = super::super::Player::launch(&path, 0.).unwrap();
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            let status = player.status();
            if status.loaded && status.prop("video-format").is_string() {
                break;
            }
            assert!(Instant::now() < until, "{status:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(player);
        drop(file);
        assert!(!path.exists());
    }
}
