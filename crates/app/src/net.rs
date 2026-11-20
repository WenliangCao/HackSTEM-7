use hackstem_providers::{HttpMethod, HttpRequest, HttpResponse};
use nsh_core::platform::HttpRequest as NshHttpRequest;
use nsh_core::prelude::fetch;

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

/// Execute a batch of weather provider requests in order.
pub async fn execute_batch(requests: Vec<HttpRequest>) -> Vec<Result<HttpResponse, String>> {
    let mut results = Vec::with_capacity(requests.len());
    for request in requests {
        results.push(execute_http(request).await);
    }
    results
}
