use omnicaliber_core::decisions::{OpenRouter, OpenRouterConfig};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::Duration,
};

type Respond = Arc<dyn Fn(&Value) -> Value + Send + Sync>;

/// Serve decision requests until the test ends, answering each with
/// `respond(request)` and recording every request.
pub(crate) fn server(
    expect_auth: &'static str,
    respond: Respond,
) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut data = Vec::new();
            let header_end = loop {
                let mut bytes = [0; 4096];
                let count = socket.read(&mut bytes).unwrap();
                assert!(count > 0);
                data.extend_from_slice(&bytes[..count]);
                if let Some(index) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    break index + 4;
                }
            };
            let headers = String::from_utf8_lossy(&data[..header_end]).to_lowercase();
            assert!(headers.contains(expect_auth), "missing auth: {headers}");
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            while data.len() < header_end + length {
                let mut bytes = [0; 4096];
                let count = socket.read(&mut bytes).unwrap();
                assert!(count > 0);
                data.extend_from_slice(&bytes[..count]);
            }
            let request: Value =
                serde_json::from_slice(&data[header_end..header_end + length]).unwrap();
            let body = respond(&request).to_string();
            captured.lock().unwrap().push(request);
            write!(
                socket,
                "HTTP/1.1 200 Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    (endpoint, requests)
}

pub(crate) fn local(url: &str) -> OpenRouter {
    OpenRouter::with_endpoint(
        "test-key",
        OpenRouterConfig {
            max_retries: 0,
            ..OpenRouterConfig::default()
        },
        url,
    )
    .unwrap()
}
