use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use hackstem_providers::{HttpMethod, HttpRequest, HttpResponse};
use nsh_core::platform::HttpRequest as NshHttpRequest;
use nsh_core::prelude::{fetch, timer};

/// Execute a pure-function `hackstem_providers::HttpRequest` through NSH's native `fetch`.
pub async fn execute_http(request: HttpRequest) -> Result<HttpResponse, String> {
    let method = match request.method {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
    };
    let mut native = NshHttpRequest::new(method, request.url);
    for (name, value) in request.headers {
        native = native.header(name, value);
    }
    if let Some(body) = request.body {
        native = native.body(body);
    }
    let response = fetch(native).await?;
    let status = response.status();
    let body = response.text().into_bytes();
    Ok(HttpResponse { status, body })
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
