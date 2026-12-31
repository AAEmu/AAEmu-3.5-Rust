use super::*;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

const TEST_HEADER_TIMEOUT: Duration = Duration::from_millis(500);
const TEST_IO_TIMEOUT: Duration = Duration::from_secs(3);

async fn listener(
    cap: usize,
    header_timeout: Duration,
) -> (SocketAddr, CancellationToken, tokio::task::JoinHandle<()>) {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    let stop = CancellationToken::new();
    let api = WebApiServer::new(Weak::new()).unwrap();
    let task = tokio::spawn(serve_listener(
        socket,
        Arc::new(api),
        stop.clone(),
        cap,
        header_timeout,
    ));
    (addr, stop, task)
}

async fn read_response(stream: &mut BufReader<TcpStream>) -> String {
    tokio::time::timeout(TEST_IO_TIMEOUT, async {
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(stream.read_line(&mut headers).await.unwrap(), 0);
        }
        let length: usize = headers
            .lines()
            .find_map(|line| {
                line.strip_prefix("content-length: ")
                    .map(|length| length.parse().unwrap())
            })
            .unwrap();
        stream.read_exact(&mut vec![0; length]).await.unwrap();
        headers
    })
    .await
    .unwrap()
}

async fn assert_closed(stream: &mut TcpStream) {
    let result = tokio::time::timeout(TEST_IO_TIMEOUT, stream.read_u8())
        .await
        .unwrap();
    assert!(
        matches!(result, Err(ref e) if matches!(
            e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
        )),
        "{result:?}"
    );
}

#[tokio::test]
async fn half_sent_request_is_closed_at_the_header_deadline() {
    let (addr, stop, task) = listener(64, TEST_HEADER_TIMEOUT).await;
    let mut client = TcpStream::connect(addr).await.unwrap();
    client.write_all(b"GET /stat").await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(50), client.read_u8())
            .await
            .is_err()
    );
    assert_closed(&mut client).await;
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn cap_refuses_extra_loopback_connection_and_idle_slots_expire() {
    let (addr, stop, task) = listener(1, Duration::from_secs(1)).await;
    let mut first = BufReader::new(TcpStream::connect(addr).await.unwrap());
    let request = b"GET /missing HTTP/1.1\r\nHost: localhost\r\n\r\n";
    first.write_all(request).await.unwrap();
    assert!(read_response(&mut first).await.starts_with("HTTP/1.1 404"));
    // A second request on the same connection is valid while it is within the idle deadline.
    first.write_all(request).await.unwrap();
    assert!(read_response(&mut first).await.starts_with("HTTP/1.1 404"));
    let mut excess = TcpStream::connect(addr).await.unwrap();
    assert_closed(&mut excess).await;
    assert_closed(first.get_mut()).await;

    let mut next = BufReader::new(TcpStream::connect(addr).await.unwrap());
    next.write_all(request).await.unwrap();
    assert!(read_response(&mut next).await.starts_with("HTTP/1.1 404"));
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn authorization_precedes_the_body_deadline() {
    use axum::http::{header, Request};
    use tokio::time::Instant;

    let mut api = WebApiServer::new(Weak::new()).unwrap();
    api.api_key = Some("synthetic-test-key".into());
    let api = Arc::new(api);
    for (auth, expected_status, expected_elapsed) in [
        ("", 401, Duration::ZERO),
        ("Bearer synthetic-test-key", 408, BODY_TIMEOUT),
    ] {
        let waiting_body =
            Body::from_stream(futures::stream::pending::<Result<Bytes, std::io::Error>>());
        let request = Request::post("/api/mail/send")
            .header(header::AUTHORIZATION, auth)
            .body(waiting_body)
            .unwrap();
        let start = Instant::now();
        let response = dispatch(State(api.clone()), request).await;
        assert_eq!(response.status(), expected_status);
        assert_eq!(response.headers()[header::CONNECTION], "close");
        assert_eq!(start.elapsed(), expected_elapsed);
    }
}
