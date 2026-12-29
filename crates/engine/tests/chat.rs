//! The chat client against a server that sends prepared bytes.

use std::time::Duration;

use kammil_core::Prompt;
use kammil_engine::{Chat, Claude};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
};

/// Serves one request; the receiver gets it, or an error if the client left.
async fn serve(parts: Vec<&'static str>) -> (String, oneshot::Receiver<(String, bool)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1/", listener.local_addr().unwrap());
    let (send, receive) = oneshot::channel();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 65536];
        let n = socket.read(&mut request).await.unwrap();
        request.truncate(n);
        for part in parts {
            if socket.write_all(part.as_bytes()).await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Wait for the client to hang up.
        let gone = tokio::time::timeout(Duration::from_secs(2), async {
            let mut byte = [0];
            !matches!(socket.read(&mut byte).await, Ok(n) if n > 0)
        });
        let gone = gone.await.unwrap_or(false);
        let _ = send.send((String::from_utf8_lossy(&request).into_owned(), gone));
    });
    (base, receive)
}

fn prompt() -> Prompt {
    Prompt { before: "Thanks for".into(), ..Default::default() }
}

const HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";

#[tokio::test]
async fn puts_a_split_stream_together() {
    let (base, request) = serve(vec![
        HEAD,
        "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\ndata: {\"choi",
        "ces\":[{\"delta\":{\"content\":\" the quick\"}}]}\n\n: ping\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\" reply\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
    ])
    .await;
    let chat = Chat::new(&base, Some("secret".into()), "m".into()).unwrap();
    assert_eq!(chat.complete(&prompt()).await.unwrap().as_deref(), Some(" the quick reply"));
    let (request, _) = request.await.unwrap();
    assert!(request.starts_with("POST /v1/chat/completions "), "{request}");
    assert!(request.to_lowercase().contains("authorization: bearer secret"), "{request}");
    assert!(request.contains("<text>Thanks for</text>"), "{request}");
}

#[tokio::test]
async fn an_error_does_not_quote_the_answer() {
    let (base, _request) = serve(vec!["HTTP/1.1 401 Unauthorized\r\nContent-Length: 10\r\n\r\nThanks for"]).await;
    let error = Chat::new(&base, None, "m".into()).unwrap().complete(&prompt()).await.unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("401") && !error.contains("Thanks"), "{error}");
}

#[tokio::test]
async fn dropping_the_request_cancels_it() {
    let (base, request) = serve(vec![HEAD, ": waiting\n\n"]).await;
    let chat = Chat::new(&base, None, "m".into()).unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(200), chat.complete(&prompt())).await.is_err());
    assert!(request.await.unwrap().1, "the connection stayed open");
}

#[tokio::test]
async fn an_unreachable_server_is_an_error() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let chat = Chat::new(&format!("http://127.0.0.1:{port}/v1"), None, "m".into()).unwrap();
    assert!(chat.complete(&prompt()).await.is_err());
}

fn claude(base: &str, model: &str) -> Claude {
    Claude::new(Some("secret".into()), model.into(), Some(base.trim_end_matches("/v1/"))).unwrap()
}

#[tokio::test]
async fn claude_answers_without_thinking() {
    let (base, request) = serve(vec![
        HEAD,
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-haiku-5-5\",\"content\":[],\"stop_reason\":null,\"stop_sequence\":null,\"usage\":{\"input_tokens\":9,\"output_tokens\":1}}}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\" the quick reply\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":4}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
    ])
    .await;
    // Cut off by the limit, so the last word may be incomplete.
    let hint = claude(&base, "claude-haiku-5-5").complete(&prompt()).await.unwrap();
    assert_eq!(hint.as_deref(), Some(" the quick"));
    let (request, _) = request.await.unwrap();
    assert!(request.starts_with("POST /v1/messages "), "{request}");
    assert!(request.to_lowercase().contains("authorization: bearer secret"), "{request}");
    assert!(request.contains(r#""thinking":{"type":"disabled"}"#), "{request}");
    assert!(request.contains(r#""effort":"low""#), "{request}");
}

#[tokio::test]
async fn a_claude_error_does_not_quote_the_text() {
    let (base, _request) = serve(vec![
        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: 81\r\n\r\n",
        "{\"type\":\"error\",\"error\":{\"type\":\"authentication_error\",\"message\":\"invalid key\"}}",
    ])
    .await;
    let error = claude(&base, "claude-haiku-5-5").complete(&prompt()).await.unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("401") || error.contains("invalid key"), "{error}");
    assert!(!error.contains("Thanks") && !error.contains("secret"), "{error}");
}
