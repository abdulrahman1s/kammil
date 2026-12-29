use anyhow::{Result, bail};
use futures_util::StreamExt;

/// Reads a stream of server-sent events until it ends or `on_data` says stop.
pub async fn read(response: reqwest::Response, mut on_data: impl FnMut(&str) -> Result<bool>) -> Result<()> {
    let status = response.status();
    if !status.is_success() {
        // Services may quote the request in an error, so the body is not shown.
        bail!("the server answered {status}");
    }
    let mut stream = response.bytes_stream();
    let mut buffer = Vec::new();
    while let Some(chunk) = stream.next().await {
        buffer.extend_from_slice(&chunk?);
        while let Some(end) = buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let line = std::str::from_utf8(&line)?.trim_end();
            let Some(data) = line.strip_prefix("data:").map(str::trim_start) else { continue };
            if data == "[DONE]" || !on_data(data)? {
                return Ok(());
            }
        }
    }
    Ok(())
}
