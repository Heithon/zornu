use std::{
    io::{self, ErrorKind, SeekFrom},
    path::Path,
};

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use cap_std::{ambient_authority, fs::Dir};
use futures_util::stream;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use zornu_types::SafeRelPath;

fn open_media(workspace: &Path, rel: &SafeRelPath) -> io::Result<std::fs::File> {
    // Use the registered, canonical root as a capability during the final open.
    let canonical = dunce::canonicalize(workspace)?;
    if canonical != workspace {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let directory = Dir::open_ambient_dir(&canonical, ambient_authority())?;
    let target = dunce::canonicalize(canonical.join(rel.as_str()))?;
    let within = target
        .strip_prefix(&canonical)
        .map_err(|_| io::Error::from(ErrorKind::PermissionDenied))?;
    let file = directory.open(within)?;
    if !file.metadata()?.is_file() {
        return Err(ErrorKind::NotFound.into());
    }
    Ok(file.into_std())
}

fn byte_range(value: &str, length: u64) -> Option<(u64, u64)> {
    let (first, last) = value.strip_prefix("bytes=")?.split_once('-')?;
    let end = length.checked_sub(1)?;
    if first.is_empty() {
        let suffix = last.parse::<u64>().ok()?;
        return (suffix > 0).then(|| (length.saturating_sub(suffix), end));
    }
    let first = first.parse::<u64>().ok()?;
    let last = if last.is_empty() {
        end
    } else {
        last.parse::<u64>().ok()?.min(end)
    };
    (first <= last).then_some((first, last))
}

fn io_response(error: &io::Error) -> Response {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => StatusCode::NOT_FOUND,
        ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
    .into_response()
}

pub(crate) async fn response(workspace: String, rel: SafeRelPath, headers: &HeaderMap) -> Response {
    let mime = mime_guess::from_path(rel.as_str()).first_or_octet_stream();
    let opened = tokio::task::spawn_blocking(move || {
        let file = open_media(Path::new(&workspace), &rel)?;
        let length = file.metadata()?.len();
        Ok::<_, io::Error>((file, length))
    })
    .await;
    let (file, length) = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err(error)) => return io_response(&error),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let mut response = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        // Project HTML and SVG share the HTTP origin with the trusted local controls.
        .header(
            header::CONTENT_SECURITY_POLICY,
            "sandbox; default-src 'none'",
        );
    let mut file = tokio::fs::File::from_std(file);
    let count = if let Some(range) = headers.get(header::RANGE) {
        let Some((first, last)) = range.to_str().ok().and_then(|s| byte_range(s, length)) else {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{length}"))],
            )
                .into_response();
        };
        if let Err(error) = file.seek(SeekFrom::Start(first)).await {
            return io_response(&error);
        }
        response = response.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {first}-{last}/{length}"),
        );
        last - first + 1
    } else {
        length
    };
    response
        .header(header::CONTENT_LENGTH, count)
        .body(file_body(file, count, ()))
        .expect("known HTTP headers and a numeric byte length")
}

/// Keep the temporary archive directory alive until completion or a client disconnect.
pub(crate) fn file_body(file: tokio::fs::File, count: u64, keep: impl Send + 'static) -> Body {
    let body = stream::try_unfold(
        (file, count, keep),
        |(mut file, remaining, keep)| async move {
            if remaining == 0 {
                return Ok(None);
            }
            let mut bytes = vec![0; remaining.min(64 * 1024) as usize];
            let n = file.read(&mut bytes).await?;
            if n == 0 {
                return Err(io::Error::from(ErrorKind::UnexpectedEof));
            }
            bytes.truncate(n);
            Ok(Some((
                Bytes::from(bytes),
                (file, remaining - n as u64, keep),
            )))
        },
    );
    Body::from_stream(body)
}
