//! Resumable, SHA-256-verified speech model download.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub downloaded: u64,
    pub total: u64,
}

pub const CANCELLED: &str = "cancelled";

const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);
const HASH_CHUNK_BYTES: usize = 1024 * 1024;

fn part_path(dest: &Path) -> PathBuf {
    match dest.file_name() {
        Some(name) => {
            let mut part_name = name.to_os_string();
            part_name.push(".part");
            dest.with_file_name(part_name)
        }
        None => dest.to_path_buf(),
    }
}

fn failure(reason: impl std::fmt::Display) -> String {
    format!("Saysee couldn't download the speech model: {reason}")
}

async fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_CHUNK_BYTES];
    loop {
        let read = file.read(&mut buf).await?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub async fn download_verified(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    sha256_hex: &str,
    total: u64,
    cancel: CancellationToken,
    mut on_progress: impl FnMut(Progress) + Send,
) -> Result<(), String> {
    if cancel.is_cancelled() {
        return Err(CANCELLED.to_string());
    }

    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await.map_err(failure)?;
    }
    let part = part_path(dest);

    let existing_len = tokio::fs::metadata(&part).await.ok().map(|m| m.len());
    let resume_from = match existing_len {
        Some(len) if len >= total => {
            tokio::fs::remove_file(&part).await.map_err(failure)?;
            0
        }
        Some(len) if len > 0 => len,
        _ => 0,
    };
    let resuming = resume_from > 0;

    let mut request = client.get(url);
    if resuming {
        request = request.header(reqwest::header::RANGE, format!("bytes={resume_from}-"));
    }
    let response = request.send().await.map_err(failure)?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!(
            "Saysee couldn't download the speech model (HTTP {}).",
            status.as_u16()
        ));
    }

    let append = resuming && status == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut downloaded = if append { resume_from } else { 0 };
    let mut file = if append {
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(&part)
            .await
            .map_err(failure)?
    } else {
        tokio::fs::File::create(&part).await.map_err(failure)?
    };

    let mut stream = response.bytes_stream();
    let mut last_emit = Instant::now();
    loop {
        if cancel.is_cancelled() {
            let _ = file.flush().await;
            return Err(CANCELLED.to_string());
        }
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                let _ = file.flush().await;
                return Err(CANCELLED.to_string());
            }
            next = stream.next() => next,
        };
        match next {
            Some(Ok(bytes)) => {
                file.write_all(&bytes).await.map_err(failure)?;
                downloaded += bytes.len() as u64;
                if last_emit.elapsed() >= PROGRESS_INTERVAL {
                    on_progress(Progress { downloaded, total });
                    last_emit = Instant::now();
                }
            }
            Some(Err(error)) => {
                let _ = file.flush().await;
                return Err(failure(error.without_url()));
            }
            None => break,
        }
    }
    file.flush().await.map_err(failure)?;
    drop(file);
    on_progress(Progress { downloaded, total });

    let actual = hash_file(&part).await.map_err(failure)?;
    if actual != sha256_hex.to_ascii_lowercase() {
        let _ = tokio::fs::remove_file(&part).await;
        return Err("The speech model download was damaged. Try again.".to_string());
    }
    tokio::fs::rename(&part, dest).await.map_err(failure)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use httpmock::prelude::*;
    use sha2::{Digest, Sha256};

    fn sha256_hex(data: &[u8]) -> String {
        hex::encode(Sha256::digest(data))
    }

    fn sample_body() -> Vec<u8> {
        (0..200u32).map(|i| (i * 37 % 251) as u8).collect()
    }

    fn progress_log() -> (Arc<Mutex<Vec<Progress>>>, impl FnMut(Progress) + Send) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&log);
        (log, move |p: Progress| {
            sink.lock().unwrap_or_else(|e| e.into_inner()).push(p);
        })
    }

    #[tokio::test]
    async fn downloads_and_verifies() {
        let server = MockServer::start();
        let data = sample_body();
        let payload = data.clone();
        let mock = server.mock(move |when, then| {
            when.method(GET).path("/model.bin");
            then.status(200).body(payload);
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("nested").join("model.bin");
        let (log, on_progress) = progress_log();
        let result = download_verified(
            &reqwest::Client::new(),
            &format!("{}/model.bin", server.base_url()),
            &dest,
            &sha256_hex(&data),
            data.len() as u64,
            CancellationToken::new(),
            on_progress,
        )
        .await;

        assert!(result.is_ok(), "{result:?}");
        mock.assert();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part_path(&dest).exists());
        let log = log.lock().unwrap_or_else(|e| e.into_inner());
        let last = log.last().expect("final progress");
        assert_eq!(last.downloaded, data.len() as u64);
        assert_eq!(last.total, data.len() as u64);
    }

    #[tokio::test]
    async fn checksum_mismatch_removes_files() {
        let server = MockServer::start();
        let data = sample_body();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/model.bin");
            then.status(200).body(data.clone());
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("model.bin");
        let result = download_verified(
            &reqwest::Client::new(),
            &format!("{}/model.bin", server.base_url()),
            &dest,
            &sha256_hex(b"something else"),
            data.len() as u64,
            CancellationToken::new(),
            |_| {},
        )
        .await;

        mock.assert();
        assert_eq!(
            result.unwrap_err(),
            "The speech model download was damaged. Try again."
        );
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn resumes_existing_part() {
        let server = MockServer::start();
        let data = sample_body();
        let rest = data[10..].to_vec();
        let mock = server.mock(move |when, then| {
            when.method(GET)
                .path("/model.bin")
                .header("range", "bytes=10-");
            then.status(206).body(rest);
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("model.bin");
        std::fs::write(part_path(&dest), &data[..10]).unwrap();
        let result = download_verified(
            &reqwest::Client::new(),
            &format!("{}/model.bin", server.base_url()),
            &dest,
            &sha256_hex(&data),
            data.len() as u64,
            CancellationToken::new(),
            |_| {},
        )
        .await;

        assert!(result.is_ok(), "{result:?}");
        mock.assert();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn restarts_when_server_returns_200_to_range() {
        let server = MockServer::start();
        let data = sample_body();
        let full = data.clone();
        let mock = server.mock(move |when, then| {
            when.method(GET)
                .path("/model.bin")
                .header("range", "bytes=10-");
            then.status(200).body(full);
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("model.bin");
        std::fs::write(part_path(&dest), &data[..10]).unwrap();
        let result = download_verified(
            &reqwest::Client::new(),
            &format!("{}/model.bin", server.base_url()),
            &dest,
            &sha256_hex(&data),
            data.len() as u64,
            CancellationToken::new(),
            |_| {},
        )
        .await;

        assert!(result.is_ok(), "{result:?}");
        mock.assert();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn cancel_before_start_keeps_part() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/model.bin");
            then.status(200).body("unused");
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("model.bin");
        std::fs::write(part_path(&dest), b"partial").unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let result = download_verified(
            &reqwest::Client::new(),
            &format!("{}/model.bin", server.base_url()),
            &dest,
            &sha256_hex(b"full body"),
            100,
            cancel,
            |_| {},
        )
        .await;

        let _ = mock;
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert_eq!(std::fs::read(part_path(&dest)).unwrap(), b"partial");
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn http_error_status_fails() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/model.bin");
            then.status(500);
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("model.bin");
        let result = download_verified(
            &reqwest::Client::new(),
            &format!("{}/model.bin", server.base_url()),
            &dest,
            &sha256_hex(b"data"),
            4,
            CancellationToken::new(),
            |_| {},
        )
        .await;

        mock.assert();
        let err = result.unwrap_err();
        assert!(err.contains("HTTP 500"), "{err}");
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }
}
