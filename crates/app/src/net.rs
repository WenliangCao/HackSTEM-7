use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    io::{Read, Write},
    net::{SocketAddrV4, TcpStream},
};

use hackstem_providers::{HttpMethod, HttpRequest, HttpResponse};
use nsh_core::platform::HttpRequest as NshHttpRequest;
#[cfg(not(target_arch = "wasm32"))]
use nsh_core::prelude::blocking;
use nsh_core::prelude::{fetch, timer};

/// Execute a pure-function `hackstem_providers::HttpRequest` through NSH's native `fetch`.
pub async fn execute_http(request: HttpRequest) -> Result<HttpResponse, String> {
    let method = match request.method {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
    };
    let mut native = NshHttpRequest::new(method, request.url.clone());
    for (name, value) in &request.headers {
        native = native.header(name.clone(), value.clone());
    }
    if let Some(body) = request.body.clone() {
        native = native.body(body);
    }
    match fetch(native).await {
        Ok(response) => Ok(HttpResponse {
            status: response.status(),
            body: response.text().into_bytes(),
        }),
        Err(error) => {
            #[cfg(not(target_arch = "wasm32"))]
            if is_loopback_http_url(&request.url) && is_cleartext_policy_error(&error) {
                return blocking(move || execute_loopback_http(&request))
                    .await
                    .map_err(|join_error| format!("loopback HTTP task failed: {join_error}"))?;
            }
            Err(error)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct LoopbackTarget {
    authority: String,
    path_and_query: String,
    port: u16,
}

fn loopback_target(url: &str) -> Option<LoopbackTarget> {
    let remainder = url.strip_prefix("http://")?;
    if remainder.contains('#') {
        return None;
    }
    let authority_end = remainder.find(['/', '?']).unwrap_or(remainder.len());
    let authority = &remainder[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, raw_port) = authority.rsplit_once(':')?;
    if !matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost"
    ) {
        return None;
    }
    let port = raw_port.parse::<u16>().ok().filter(|port| *port > 0)?;
    let tail = &remainder[authority_end..];
    let path_and_query = match tail {
        "" => "/".to_owned(),
        tail if tail.starts_with('?') => format!("/{tail}"),
        tail => tail.to_owned(),
    };
    if path_and_query.bytes().any(|byte| byte.is_ascii_control()) {
        return None;
    }
    Some(LoopbackTarget {
        authority: authority.to_owned(),
        path_and_query,
        port,
    })
}

pub(crate) fn is_loopback_http_url(url: &str) -> bool {
    loopback_target(url).is_some()
}

fn is_cleartext_policy_error(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    [
        "app transport security",
        "cleartext http traffic",
        "cleartext traffic not permitted",
        "insecure connection",
        "not permitted by network security policy",
    ]
    .iter()
    .any(|marker| error.contains(marker))
}

#[cfg(not(target_arch = "wasm32"))]
fn execute_loopback_http(request: &HttpRequest) -> Result<HttpResponse, String> {
    let target = loopback_target(&request.url).ok_or("HTTP target is not a local loopback URL")?;
    let address = SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, target.port);
    let mut stream = TcpStream::connect_timeout(&address.into(), Duration::from_secs(3))
        .map_err(|error| format!("loopback connect failed: {error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| format!("loopback read timeout setup failed: {error}"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| format!("loopback write timeout setup failed: {error}"))?;

    let method = match request.method {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
    };
    let body = request.body.as_deref().unwrap_or_default();
    let mut wire = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        target.path_and_query, target.authority
    )
    .into_bytes();
    for (name, value) in &request.headers {
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "host" | "connection" | "content-length" | "transfer-encoding"
        ) || !valid_header_name(name)
            || value.bytes().any(|byte| matches!(byte, b'\r' | b'\n' | 0))
        {
            continue;
        }
        wire.extend_from_slice(name.as_bytes());
        wire.extend_from_slice(b": ");
        wire.extend_from_slice(value.as_bytes());
        wire.extend_from_slice(b"\r\n");
    }
    wire.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    wire.extend_from_slice(body);
    stream
        .write_all(&wire)
        .map_err(|error| format!("loopback write failed: {error}"))?;

    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|error| format!("loopback read failed: {error}"))?;
    parse_http_response(&response)
}

#[cfg(not(target_arch = "wasm32"))]
fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_http_response(response: &[u8]) -> Result<HttpResponse, String> {
    let header_end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or("loopback response has no HTTP header terminator")?;
    let header_text = std::str::from_utf8(&response[..header_end])
        .map_err(|_| "loopback response headers are not valid ASCII")?;
    let mut lines = header_text.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_ascii_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or("loopback response has an invalid status line")?;
    let chunked = lines.any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
        })
    });
    let raw_body = &response[header_end + 4..];
    let body = if chunked {
        decode_chunked_body(raw_body)?
    } else {
        raw_body.to_vec()
    };
    Ok(HttpResponse { status, body })
}

#[cfg(not(target_arch = "wasm32"))]
fn decode_chunked_body(mut input: &[u8]) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    loop {
        let line_end = input
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or("malformed chunked response size")?;
        let size_text = std::str::from_utf8(&input[..line_end])
            .map_err(|_| "malformed chunked response size")?;
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or_default(), 16)
            .map_err(|_| "malformed chunked response size")?;
        input = &input[line_end + 2..];
        if size == 0 {
            return Ok(output);
        }
        if input.len() < size + 2 || &input[size..size + 2] != b"\r\n" {
            return Err("truncated chunked response body".to_owned());
        }
        output.extend_from_slice(&input[..size]);
        input = &input[size + 2..];
    }
}

/// Execute an HTTP request bounded by `timeout_secs`, failing cleanly on timeout.
pub async fn execute_http_with_timeout(
    request: HttpRequest,
    timeout_secs: u64,
) -> Result<HttpResponse, String> {
    let mut req_fut = pin!(execute_http(request));
    let mut deadline = pin!(timer(Duration::from_secs(timeout_secs.max(1))));
    poll_fn(|cx| {
        if let Poll::Ready(result) = req_fut.as_mut().poll(cx) {
            return Poll::Ready(result);
        }
        if deadline.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(format!("request timed out after {timeout_secs}s")));
        }
        Poll::Pending
    })
    .await
}
/// Execute a batch of weather provider requests in order.
pub async fn execute_batch(requests: Vec<HttpRequest>) -> Vec<Result<HttpResponse, String>> {
    let mut results = Vec::with_capacity(requests.len());
    for request in requests {
        results.push(execute_http(request).await);
    }
    results
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn only_plain_http_localhost_targets_are_eligible_for_fallback() {
        assert!(is_loopback_http_url(
            "http://127.0.0.1:8788/v1/chat/completions"
        ));
        assert!(is_loopback_http_url("http://localhost:8788/v1"));
        assert!(!is_loopback_http_url("https://127.0.0.1:8788/v1"));
        assert!(!is_loopback_http_url("http://127.0.0.2:8788/v1"));
        assert!(!is_loopback_http_url("http://example.com:8788/v1"));
        assert!(!is_loopback_http_url("http://user@127.0.0.1:8788/v1"));
        assert!(!is_loopback_http_url("http://127.0.0.1:0/v1"));
    }

    #[test]
    fn only_system_cleartext_policy_errors_trigger_fallback() {
        assert!(is_cleartext_policy_error(
            "The resource could not be loaded because the App Transport Security policy requires a secure connection"
        ));
        assert!(is_cleartext_policy_error(
            "Cleartext HTTP traffic to 127.0.0.1 not permitted"
        ));
        assert!(!is_cleartext_policy_error("connection refused"));
        assert!(!is_cleartext_policy_error("network is unreachable"));
        assert!(!is_cleartext_policy_error("request timed out"));
    }

    #[test]
    fn loopback_client_posts_json_and_parses_response_status_and_body() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let port = listener.local_addr().expect("listener address").port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept loopback request");
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .expect("read timeout");
            let mut request = Vec::new();
            let mut chunk = [0_u8; 1024];
            loop {
                let read = stream.read(&mut chunk).expect("read request");
                request.extend_from_slice(&chunk[..read]);
                let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n")
                else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                if request.len() >= header_end + 4 + length {
                    break;
                }
            }
            assert!(request.starts_with(b"POST /v1/chat/completions HTTP/1.1\r\n"));
            assert!(request.windows(11).any(|window| window == b"hello world"));
            stream
                .write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}")
                .expect("write test response");
        });
        let request = HttpRequest::post_json(
            format!("http://127.0.0.1:{port}/v1/chat/completions"),
            b"hello world".to_vec(),
        );

        let response = execute_loopback_http(&request).expect("execute local HTTP request");
        server.join().expect("test server completes");
        assert_eq!(response.status, 201);
        assert_eq!(response.body, br#"{"ok":true}"#);
    }

    #[test]
    fn chunked_loopback_response_is_decoded() {
        let response =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\ntest\r\n0\r\n\r\n";
        let parsed = parse_http_response(response).expect("parse chunked response");
        assert_eq!(parsed.body, b"test");
    }
}
