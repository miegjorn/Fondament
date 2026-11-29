//! `/raw/<id>@<version>` with a versioned registry configured (#65).
//!
//! The registry is an S3-compatible store; here it is a tiny local mock that answers
//! path-style GETs (`/<bucket>/<key>`) from a fixed map and 404s (NoSuchKey) otherwise.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use axum::{body::Body, http::{Request, StatusCode}};
use fondament_server::{router_with_registry, RegistryConfig};
use tower::ServiceExt;

const BUCKET: &str = "fondament-registry";

struct MockRegistry {
    url: String,
    gets: Arc<Mutex<Vec<String>>>,
}

impl MockRegistry {
    /// `objects` maps an S3 key (e.g. `fondament/foo/latest`) to its body.
    fn start(objects: HashMap<String, String>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let gets = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&gets);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let key = path
                    .trim_start_matches('/')
                    .strip_prefix(&format!("{BUCKET}/"))
                    .unwrap_or("")
                    .split('?')
                    .next()
                    .unwrap_or("")
                    .to_string();
                log.lock().unwrap().push(key.clone());
                let resp = match objects.get(&key) {
                    Some(body) => format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                    None => {
                        let xml = format!(
                            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>NoSuchKey</Code><Message>The specified key does not exist.</Message><Key>{key}</Key></Error>"
                        );
                        format!(
                            "HTTP/1.1 404 Not Found\r\ncontent-type: application/xml\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{xml}",
                            xml.len()
                        )
                    }
                };
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        Self { url, gets }
    }

    fn gets(&self) -> Vec<String> {
        self.gets.lock().unwrap().clone()
    }
}

/// A definitions dir holding `fondament/foo` at version 1.2.0.
fn definitions() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("fondament");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(
        sub.join("foo.yaml"),
        "id: fondament/foo\nversion: \"1.2.0\"\nkind: role\ncontext: \"You are foo.\"\n",
    )
    .unwrap();
    let path = dir.path().to_path_buf();
    (dir, path)
}

fn app(defs: PathBuf, registry: Option<&MockRegistry>) -> axum::Router {
    router_with_registry(
        defs,
        "http://farga-does-not-exist:7500".into(),
        registry.map(|r| RegistryConfig { url: r.url.clone(), bucket: BUCKET.into() }),
    )
}

async fn get(app: axum::Router, uri: &str) -> (StatusCode, String) {
    let resp = app
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn latest_resolves_from_the_tree_when_the_registry_has_no_such_id() {
    // The reported bug: registry configured, id not published there, `@latest` was 404.
    let (_d, defs) = definitions();
    let reg = MockRegistry::start(HashMap::new());
    let (status, body) = get(app(defs, Some(&reg)), "/raw/fondament/foo@latest").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert!(body.contains("id: fondament/foo"));
    assert!(reg.gets().contains(&"fondament/foo/latest".to_string()), "registry is tried first");
}

#[tokio::test]
async fn exact_and_partial_versions_that_match_the_tree_resolve() {
    let (_d, defs) = definitions();
    let reg = MockRegistry::start(HashMap::new());
    for v in ["1.2.0", "1.2", "1"] {
        let (status, _) = get(app(defs.clone(), Some(&reg)), &format!("/raw/fondament/foo@{v}")).await;
        assert_eq!(status, StatusCode::OK, "@{v} should match tree version 1.2.0");
    }
}

#[tokio::test]
async fn versions_that_do_not_match_the_tree_are_404() {
    let (_d, defs) = definitions();
    let reg = MockRegistry::start(HashMap::new());
    for v in ["2", "1.3", "1.2.1", "1.20", "9.9.9"] {
        let (status, _) = get(app(defs.clone(), Some(&reg)), &format!("/raw/fondament/foo@{v}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "@{v} must not match tree version 1.2.0");
    }
}

#[tokio::test]
async fn unknown_id_is_404_even_for_latest() {
    let (_d, defs) = definitions();
    let reg = MockRegistry::start(HashMap::new());
    let (status, _) = get(app(defs, Some(&reg)), "/raw/fondament/nope@latest").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_published_registry_version_wins_over_the_tree() {
    let (_d, defs) = definitions();
    let mut objects = HashMap::new();
    objects.insert("fondament/foo/latest".to_string(), "3.0.0\n".to_string());
    objects.insert(
        "fondament/foo/3.0.0.yaml".to_string(),
        "id: fondament/foo\nversion: \"3.0.0\"\nfrom: registry\n".to_string(),
    );
    let reg = MockRegistry::start(objects);
    let (status, body) = get(app(defs, Some(&reg)), "/raw/fondament/foo@latest").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("from: registry"), "registry copy must win, got: {body}");
}

#[tokio::test]
async fn head_and_no_suffix_never_touch_the_registry() {
    let (_d, defs) = definitions();
    let reg = MockRegistry::start(HashMap::new());
    for uri in ["/raw/fondament/foo@head", "/raw/fondament/foo"] {
        let (status, body) = get(app(defs.clone(), Some(&reg)), uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert!(body.contains("id: fondament/foo"));
    }
    assert!(reg.gets().is_empty(), "no registry request expected, got {:?}", reg.gets());
}

#[tokio::test]
async fn without_a_registry_a_version_suffix_is_served_from_the_tree_as_before() {
    let (_d, defs) = definitions();
    let (status, body) = get(app(defs, None), "/raw/fondament/foo@latest").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("id: fondament/foo"));
}
