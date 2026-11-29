//! End-to-end tests for `fondament-cli sweep` (default, `--tree`, `--deep`)
//! against a local mock of the Anthropic API. No real API key is used.

mod common;

use std::path::Path;
use std::process::{Command, Output};

use common::{messages_response, messages_response_with_usage, MockApi};

const REPORT_WITH_HIGH: &str = r#"{"conflicts":[{"id":"c1","severity":"high","kind":"access_control",
  "description":"role grants what org policy forbids","layers":["org","role"],"resolution":"requires_human"}],
  "convergence":[{"id":"v1","description":"overlap","suggestion":"extract a shared discipline"}]}"#;
const REPORT_EMPTY: &str = r#"{"conflicts":[],"convergence":[]}"#;

/// Routes by request shape: tree-wide requests carry `output_config`; per-definition ones do not.
fn router(tree_report: &'static str) -> impl Fn(&str) -> (u16, String) + Send + 'static {
    move |body| {
        if body.contains("output_config") {
            (200, messages_response(tree_report))
        } else {
            (200, messages_response(r#"{"verdict":"valid","reason":"ok"}"#))
        }
    }
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let defs = dir.path().join("definitions");
    std::fs::create_dir_all(&defs).unwrap();
    std::fs::write(
        defs.join("alpha.yaml"),
        "id: roles/alpha\nkind: role\ncontext: |\n  You are alpha, responsible for widgets.\n",
    )
    .unwrap();
    std::fs::write(
        defs.join("beta.yaml"),
        "id: roles/beta\nkind: role\ncontext: |\n  You are beta, responsible for gadgets.\n",
    )
    .unwrap();
    dir
}

fn sweep(cwd: &Path, args: &[&str], base_url: Option<&str>, key: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fondament-cli"));
    cmd.arg("sweep").args(args).current_dir(cwd).env_remove("XAI_API_KEY").env_remove("ANTHROPIC_API_KEY");
    if let Some(k) = key {
        cmd.env("ANTHROPIC_API_KEY", k);
    }
    if let Some(u) = base_url {
        cmd.env("ANTHROPIC_BASE_URL", u);
    }
    cmd.output().expect("run fondament-cli")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn default_sweep_is_per_definition_only() {
    let dir = fixture();
    let mock = MockApi::start(router(REPORT_EMPTY));
    let out = sweep(dir.path(), &[], Some(&mock.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 2, "one call per definition with context");
    assert!(reqs.iter().all(|r| !r.contains("output_config")), "no tree-wide call by default");
    assert!(stdout(&out).contains("✓ roles/alpha"));
    assert!(!stdout(&out).contains("Tree-wide sweep"));
}

#[test]
fn tree_mode_makes_one_request_and_prints_findings() {
    let dir = fixture();
    let mock = MockApi::start(router(REPORT_WITH_HIGH));
    let out = sweep(dir.path(), &["--tree"], Some(&mock.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0), "findings alone do not fail: {}", stderr(&out));
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 1);
    let text = stdout(&out);
    assert!(text.contains("Tree-wide sweep: 1 conflict(s), 1 convergence opportunity(ies)"));
    assert!(text.contains("✗ [high] c1 (access_control)"));
    assert!(!text.contains("✓ roles/"), "per-definition verdicts must not appear with --tree");
}

#[test]
fn tree_request_carries_summary_schema_and_no_sampling_params() {
    let dir = fixture();
    let mock = MockApi::start(router(REPORT_EMPTY));
    let out = sweep(dir.path(), &["--tree"], Some(&mock.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let body: serde_json::Value = serde_json::from_str(&mock.requests()[0]).unwrap();
    let user = body["messages"][0]["content"].as_str().unwrap();
    assert!(user.contains("## roles/alpha") && user.contains("## roles/beta"));
    assert!(user.contains("responsible for widgets"));
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    assert!(body.get("temperature").is_none() && body.get("top_p").is_none() && body.get("top_k").is_none());
}

#[test]
fn fail_on_high_exits_nonzero_only_when_a_high_conflict_exists() {
    let dir = fixture();
    let high = MockApi::start(router(REPORT_WITH_HIGH));
    let out = sweep(dir.path(), &["--tree", "--fail-on", "high"], Some(&high.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("high-severity"));
    assert!(stdout(&out).contains("c1"), "report is still printed before failing");

    let none = MockApi::start(router(REPORT_EMPTY));
    let out = sweep(dir.path(), &["--tree", "--fail-on", "high"], Some(&none.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn json_output_is_parseable() {
    let dir = fixture();
    let mock = MockApi::start(router(REPORT_WITH_HIGH));
    let out = sweep(dir.path(), &["--tree", "--json"], Some(&mock.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let v: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("stdout is pure JSON");
    assert_eq!(v["conflicts"][0]["id"], "c1");
    assert_eq!(v["convergence"][0]["id"], "v1");
}

#[test]
fn deep_prints_per_definition_verdicts_then_tree_report() {
    let dir = fixture();
    let mock = MockApi::start(router(REPORT_WITH_HIGH));
    let out = sweep(dir.path(), &["--deep"], Some(&mock.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 3, "2 per-definition calls + 1 tree-wide call");
    assert_eq!(reqs.iter().filter(|r| r.contains("output_config")).count(), 1);
    let text = stdout(&out);
    assert!(text.find("✓ roles/alpha").unwrap() < text.find("Tree-wide sweep").unwrap());
}

#[test]
fn path_filter_limits_the_tree_summary() {
    let dir = fixture();
    let mock = MockApi::start(router(REPORT_EMPTY));
    let out = sweep(dir.path(), &["--tree", "roles/alpha"], Some(&mock.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let body = &mock.requests()[0];
    assert!(body.contains("roles/alpha") && !body.contains("roles/beta"));
}

#[test]
fn missing_key_exits_2_before_any_request() {
    let dir = fixture();
    let mock = MockApi::start(router(REPORT_EMPTY));
    for args in [&["--tree"][..], &["--deep"][..]] {
        let out = sweep(dir.path(), args, Some(&mock.base_url), None);
        assert_eq!(out.status.code(), Some(2), "args {args:?}: {}", stderr(&out));
        assert!(stderr(&out).contains("ANTHROPIC_API_KEY"));
    }
    assert!(mock.requests().is_empty(), "no network call without a key");
}

#[test]
fn api_failures_are_reported_not_silently_empty() {
    let dir = fixture();
    let unauthorized = MockApi::start(|_| (401, "{}".into()));
    let out = sweep(dir.path(), &["--tree"], Some(&unauthorized.base_url), Some("bad"));
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("authentication failed"));
    assert_eq!(unauthorized.requests().len(), 1, "401 is not retried");

    let refusal = MockApi::start(|_| {
        (200, serde_json::json!({"stop_reason": "refusal", "content": []}).to_string())
    });
    let out = sweep(dir.path(), &["--tree"], Some(&refusal.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("declined"));
    assert!(!stdout(&out).contains("Tree-wide sweep"), "an error must not print an empty report");
}

#[test]
fn flags_that_need_a_mode_are_rejected_without_one() {
    let dir = fixture();
    let out = sweep(dir.path(), &["--fail-on", "high"], None, Some("test"));
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("--tree or --deep"));

    let out = sweep(dir.path(), &["--tree", "--deep"], None, Some("test"));
    assert_ne!(out.status.code(), Some(0), "--tree and --deep conflict");
}

#[test]
fn tree_mode_prints_token_usage_on_stderr_and_keeps_json_stdout_pure() {
    let dir = fixture();
    let mock = MockApi::start(|body| {
        if body.contains("output_config") {
            (200, messages_response_with_usage(REPORT_WITH_HIGH, 1243, 3102))
        } else {
            (200, messages_response(r#"{"verdict":"valid","reason":"ok"}"#))
        }
    });
    let out = sweep(dir.path(), &["--tree", "--json"], Some(&mock.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert!(stderr(&out).contains("tokens: 1243 in, 3102 out"), "stderr: {}", stderr(&out));
    let v: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("stdout is pure JSON");
    let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, vec!["conflicts", "convergence"], "usage must not leak into the report JSON");
}

#[test]
fn no_usage_line_when_the_response_has_none() {
    let dir = fixture();
    let mock = MockApi::start(router(REPORT_EMPTY));
    let out = sweep(dir.path(), &["--tree"], Some(&mock.base_url), Some("test"));
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert!(!stderr(&out).contains("tokens:"), "stderr: {}", stderr(&out));
}
