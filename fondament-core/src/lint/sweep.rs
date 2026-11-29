// Deep semantic sweep — LLM-assisted, runs on schedule or CLI trigger.
//
// Sends a summary of the definition tree to the Anthropic Messages API and
// parses a structured (JSON-schema constrained) response into a `SweepReport`.
// There is no official Anthropic Rust SDK, so this talks to the HTTP API
// directly via `reqwest`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const DEFAULT_MODEL: &str = "claude-opus-5-5";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const MAX_TOKENS: u32 = 16_000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_ATTEMPTS: u32 = 4;

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SweepReport {
    #[serde(default)]
    pub conflicts: Vec<SweepConflict>,
    #[serde(default)]
    pub convergence: Vec<ConvergenceOpportunity>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct SweepConflict {
    pub id: String,
    /// "high" | "low"
    pub severity: String,
    /// "access_control" | "goal_overlap" | ...
    pub kind: String,
    pub description: String,
    #[serde(default)]
    pub layers: Vec<String>,
    /// "requires_human" | "suggested_merge"
    pub resolution: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct ConvergenceOpportunity {
    pub id: String,
    pub description: String,
    pub suggestion: String,
}

/// Token usage reported by the API for one sweep request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// A sweep report together with the usage the API reported for producing it
/// (`None` when the response carried no usable `usage` object).
#[derive(Debug, PartialEq)]
pub struct SweepOutcome {
    pub report: SweepReport,
    pub usage: Option<SweepUsage>,
}

#[derive(Debug, Error)]
pub enum SweepError {
    #[error("ANTHROPIC_API_KEY is not set")]
    MissingApiKey,
    #[error("authentication failed ({0}): check ANTHROPIC_API_KEY")]
    Auth(u16),
    #[error("rate limited by the Anthropic API after {0} attempts")]
    RateLimited(u32),
    #[error("Anthropic API error {status}: {body}")]
    Api { status: u16, body: String },
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("model declined the request (stop_reason=refusal)")]
    Refused,
    #[error("response was truncated (max_tokens reached)")]
    Truncated,
    #[error("response contained no text block")]
    EmptyResponse,
    #[error("could not parse sweep report: {0}")]
    Parse(#[from] serde_json::Error),
}

/// Run the semantic sweep against `tree_summary`.
///
/// Reads `ANTHROPIC_API_KEY` from the environment. `FONDAMENT_SWEEP_MODEL`
/// overrides the default model and `ANTHROPIC_BASE_URL` the endpoint.
pub async fn run_sweep(tree_summary: &str) -> Result<SweepReport, SweepError> {
    run_sweep_with_usage(tree_summary).await.map(|outcome| outcome.report)
}

/// Like [`run_sweep`], but also returns the token usage the API reported.
pub async fn run_sweep_with_usage(tree_summary: &str) -> Result<SweepOutcome, SweepError> {
    let key = std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .filter(|k| !k.is_empty())
        .ok_or(SweepError::MissingApiKey)?;
    let model = std::env::var("FONDAMENT_SWEEP_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into());
    let base = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_else(|_| DEFAULT_BASE_URL.into());
    sweep_with(&base, &key, &model, tree_summary, Duration::from_secs(1)).await
}

async fn sweep_with(
    base_url: &str,
    api_key: &str,
    model: &str,
    tree_summary: &str,
    backoff: Duration,
) -> Result<SweepOutcome, SweepError> {
    let client = reqwest::Client::builder().timeout(REQUEST_TIMEOUT).build()?;
    let body = request_body(model, tree_summary);
    let url = format!("{}/v1/messages", base_url.trim_end_matches('/'));

    let mut attempt = 0;
    loop {
        attempt += 1;
        let sent = client
            .post(&url)
            .header("x-api-key", api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .json(&body)
            .send()
            .await;

        let retry_after = match sent {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    let json: Value = resp.json().await?;
                    return parse_response(&json);
                }
                let retry_after = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(Duration::from_secs);
                let code = status.as_u16();
                let text = resp.text().await.unwrap_or_default();
                match code {
                    401 | 403 => return Err(SweepError::Auth(code)),
                    429 | 500..=599 if attempt < MAX_ATTEMPTS => retry_after,
                    429 => return Err(SweepError::RateLimited(attempt)),
                    _ => return Err(SweepError::Api { status: code, body: text }),
                }
            }
            Err(e) if (e.is_timeout() || e.is_connect()) && attempt < MAX_ATTEMPTS => None,
            Err(e) => return Err(e.into()),
        };

        let delay = retry_after.unwrap_or_else(|| backoff * 2u32.pow(attempt - 1));
        tracing::warn!(attempt, ?delay, "sweep request failed transiently; retrying");
        tokio::time::sleep(delay).await;
    }
}

fn report_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "conflicts": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "severity": {"type": "string", "enum": ["high", "low"]},
                        "kind": {"type": "string"},
                        "description": {"type": "string"},
                        "layers": {"type": "array", "items": {"type": "string"}},
                        "resolution": {"type": "string", "enum": ["requires_human", "suggested_merge"]}
                    },
                    "required": ["id", "severity", "kind", "description", "layers", "resolution"],
                    "additionalProperties": false
                }
            },
            "convergence": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "description": {"type": "string"},
                        "suggestion": {"type": "string"}
                    },
                    "required": ["id", "description", "suggestion"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["conflicts", "convergence"],
        "additionalProperties": false
    })
}

const SYSTEM_PROMPT: &str = "You review the definition tree of an agent platform for semantic problems that \
structural linting cannot catch. Report only real findings; return empty arrays when there are none.\n\n\
Conflicts to look for: conflicting goals between roles at the same layer; incompatible strategies; \
REST/API endpoint overlap across projects; access-control drift (role-level permissions contradicting \
org-layer policy); goal definition conflicts across initiatives. For each, set severity (\"high\" or \"low\"), \
a short kind slug (e.g. access_control, goal_overlap), the layers/definition ids involved, and a resolution \
(\"requires_human\" or \"suggested_merge\").\n\n\
Convergence opportunities: disciplines with significant overlap that suggest a shared primitive.";

fn request_body(model: &str, tree_summary: &str) -> Value {
    json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "system": SYSTEM_PROMPT,
        "messages": [{
            "role": "user",
            "content": format!("Definition tree summary:\n\n{tree_summary}")
        }],
        "output_config": {
            "format": {"type": "json_schema", "schema": report_schema()}
        }
    })
}

fn parse_usage(json: &Value) -> Option<SweepUsage> {
    let usage = json.get("usage")?;
    Some(SweepUsage {
        input_tokens: usage.get("input_tokens")?.as_u64()?,
        output_tokens: usage.get("output_tokens")?.as_u64()?,
    })
}

fn parse_response(json: &Value) -> Result<SweepOutcome, SweepError> {
    match json["stop_reason"].as_str() {
        Some("refusal") => return Err(SweepError::Refused),
        Some("max_tokens") => return Err(SweepError::Truncated),
        _ => {}
    }
    let text = json["content"]
        .as_array()
        .and_then(|blocks| blocks.iter().find(|b| b["type"].as_str() == Some("text")))
        .and_then(|b| b["text"].as_str())
        .ok_or(SweepError::EmptyResponse)?;
    let report = serde_json::from_str(text.trim())?;
    Ok(SweepOutcome { report, usage: parse_usage(json) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn ok_body(text: &str) -> String {
        json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]}).to_string()
    }

    #[test]
    fn parses_full_report() {
        let text = r#"{"conflicts":[{"id":"c1","severity":"high","kind":"access_control",
            "description":"d","layers":["org","role"],"resolution":"requires_human"}],
            "convergence":[{"id":"v1","description":"d","suggestion":"s"}]}"#;
        let report = parse_response(&serde_json::from_str(&ok_body(text)).unwrap()).unwrap().report;
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(report.conflicts[0].layers, vec!["org", "role"]);
        assert_eq!(report.convergence[0].suggestion, "s");
    }

    #[test]
    fn parses_empty_report() {
        let v: Value = serde_json::from_str(&ok_body(r#"{"conflicts":[],"convergence":[]}"#)).unwrap();
        assert_eq!(parse_response(&v).unwrap().report, SweepReport::default());
    }

    fn body_with_usage(usage: Value) -> Value {
        json!({
            "stop_reason": "end_turn",
            "content": [{"type": "text", "text": r#"{"conflicts":[],"convergence":[]}"#}],
            "usage": usage
        })
    }

    #[test]
    fn parses_token_usage() {
        let v = body_with_usage(json!({"input_tokens": 1243, "output_tokens": 3102}));
        let outcome = parse_response(&v).unwrap();
        assert_eq!(outcome.usage, Some(SweepUsage { input_tokens: 1243, output_tokens: 3102 }));
        assert_eq!(outcome.report, SweepReport::default());
    }

    #[test]
    fn absent_or_partial_usage_is_none_not_an_error() {
        let no_usage: Value = serde_json::from_str(&ok_body(r#"{"conflicts":[],"convergence":[]}"#)).unwrap();
        assert_eq!(parse_response(&no_usage).unwrap().usage, None);
        let partial = body_with_usage(json!({"input_tokens": 5}));
        assert_eq!(parse_response(&partial).unwrap().usage, None);
        let wrong_type = body_with_usage(json!({"input_tokens": "5", "output_tokens": 7}));
        assert_eq!(parse_response(&wrong_type).unwrap().usage, None);
    }

    #[test]
    fn refusal_and_truncation_are_errors() {
        let v = json!({"stop_reason": "refusal", "content": []});
        assert!(matches!(parse_response(&v), Err(SweepError::Refused)));
        let v = json!({"stop_reason": "max_tokens", "content": [{"type":"text","text":"{"}]});
        assert!(matches!(parse_response(&v), Err(SweepError::Truncated)));
    }

    #[test]
    fn missing_text_and_bad_json_are_errors() {
        let v = json!({"stop_reason": "end_turn", "content": [{"type": "thinking"}]});
        assert!(matches!(parse_response(&v), Err(SweepError::EmptyResponse)));
        let v: Value = serde_json::from_str(&ok_body("not json")).unwrap();
        assert!(matches!(parse_response(&v), Err(SweepError::Parse(_))));
    }

    #[test]
    fn request_body_uses_structured_output_and_no_sampling_params() {
        let b = request_body("m", "summary");
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        assert!(b.get("temperature").is_none());
        assert!(b["messages"][0]["content"].as_str().unwrap().contains("summary"));
    }

    /// Serve one canned HTTP response per entry in `responses`, then stop.
    async fn mock_server(responses: Vec<(u16, String)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (status, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 65536];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn retries_rate_limit_then_succeeds() {
        let base = mock_server(vec![
            (429, "{}".into()),
            (200, ok_body(r#"{"conflicts":[],"convergence":[{"id":"v","description":"d","suggestion":"s"}]}"#)),
        ])
        .await;
        let r = sweep_with(&base, "k", "m", "t", Duration::from_millis(1)).await.unwrap();
        assert_eq!(r.report.convergence.len(), 1);
    }

    #[tokio::test]
    async fn auth_failure_is_not_retried() {
        let base = mock_server(vec![(401, "{}".into())]).await;
        let e = sweep_with(&base, "k", "m", "t", Duration::from_millis(1)).await.unwrap_err();
        assert!(matches!(e, SweepError::Auth(401)));
    }

    #[tokio::test]
    async fn persistent_rate_limit_gives_up() {
        let base = mock_server(vec![(429, "{}".into()); MAX_ATTEMPTS as usize]).await;
        let e = sweep_with(&base, "k", "m", "t", Duration::from_millis(1)).await.unwrap_err();
        assert!(matches!(e, SweepError::RateLimited(n) if n == MAX_ATTEMPTS));
    }

    #[tokio::test]
    async fn client_error_surfaces_body() {
        let base = mock_server(vec![(400, "bad".into())]).await;
        let e = sweep_with(&base, "k", "m", "t", Duration::from_millis(1)).await.unwrap_err();
        assert!(matches!(e, SweepError::Api { status: 400, ref body } if body == "bad"));
    }
}
