//! Minimal HTTP health endpoints (`/health/live`, `/health/ready`), served on the ports of the
//! `urls` setting (the `ASPNETCORE_URLS` environment variable is still accepted for it), for
//! orchestrators and container health checks. No checks are registered, so both report `Healthy`.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

/// Maximum time a health-check peer gets to send its request headers and read the response.
const HEALTH_IO_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum concurrent HTTP health connections.
const MAX_CONCURRENT_HEALTH: usize = 64;

/// Extracts the ports of a `;`-separated URL list (`http://+:5000;http://localhost:5001`).
pub fn ports_from_urls(urls: &str) -> Vec<u16> {
    urls.split(';')
        .filter_map(|u| {
            let u = u.trim();
            let rest = u.split_once("://").map_or(u, |(_, r)| r);
            let authority = rest.split('/').next()?;
            let default = if u.starts_with("https") { 443 } else { 80 };
            match authority.rsplit_once(':') {
                Some((_, p)) if !p.ends_with(']') => p.parse().ok(),
                _ => Some(default),
            }
        })
        .collect()
}

fn response_for(request: &str) -> &'static str {
    let path = request
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("");
    let path = path.split('?').next().unwrap_or("");
    match path {
        "/health/live" | "/health/ready" => {
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store, no-cache\r\nContent-Length: 7\r\nConnection: close\r\n\r\nHealthy"
        }
        _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    }
}

async fn serve(mut stream: TcpStream) {
    let _ = tokio::time::timeout(HEALTH_IO_TIMEOUT, async {
        let mut buf = Vec::with_capacity(1024);
        let mut chunk = [0u8; 1024];
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 8192 {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let _ = stream
            .write_all(response_for(&String::from_utf8_lossy(&buf)).as_bytes())
            .await;
        let _ = stream.shutdown().await;
    })
    .await;
}

fn bind_host(host: Option<&str>) -> &str {
    match host {
        None | Some("*") => "0.0.0.0",
        Some(host) => host,
    }
}

/// Serves health checks until `shutdown` is cancelled.
pub async fn run(
    host: Option<&str>,
    port: u16,
    shutdown: CancellationToken,
) -> std::io::Result<()> {
    let listener = TcpListener::bind((bind_host(host), port)).await?;
    tracing::info!("Health checks listening on {}", listener.local_addr()?);
    let permits = Arc::new(Semaphore::new(MAX_CONCURRENT_HEALTH));
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => return Ok(()),
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let Ok(permit) = permits.clone().try_acquire_owned() else {
                        drop(stream);
                        continue;
                    };
                    tokio::spawn(async move {
                        let _permit = permit;
                        serve(stream).await;
                    });
                }
                Err(e) => {
                    tracing::debug!("Health listener accept error: {e}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_urls() {
        assert_eq!(
            ports_from_urls("http://+:5000;https://localhost:5001/"),
            vec![5000, 5001]
        );
        assert_eq!(ports_from_urls("http://example"), vec![80]);
    }

    #[test]
    fn uses_the_configured_host_or_all_ipv4_interfaces() {
        assert_eq!(bind_host(None), "0.0.0.0");
        assert_eq!(bind_host(Some("*")), "0.0.0.0");
        assert_eq!(bind_host(Some("127.0.0.1")), "127.0.0.1");
        assert_eq!(bind_host(Some("::1")), "::1");
    }

    #[test]
    fn routes() {
        assert!(response_for("GET /health/live HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200"));
        assert!(response_for("GET /health/ready?x=1 HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200"));
        assert!(response_for("GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
    }
}
