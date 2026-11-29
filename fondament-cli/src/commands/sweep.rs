use anyhow::anyhow;
use fondament_core::lint::summary::{build_tree_summary, SummaryOptions};
use fondament_core::lint::sweep::{run_sweep_with_usage, SweepError, SweepReport};

/// Exit code used when a tree-wide sweep is requested without `ANTHROPIC_API_KEY`.
/// Distinct from 1 (findings / runtime failure) so callers can tell the two apart.
pub const EXIT_MISSING_KEY: i32 = 2;

#[derive(Debug, Default, Clone)]
pub struct Opts {
    /// Tree-wide report only.
    pub tree: bool,
    /// Per-definition check, then the tree-wide report.
    pub deep: bool,
    /// Include whole definition contexts in the tree summary.
    pub full: bool,
    /// Print the tree-wide report as JSON (with `--tree` only).
    pub json: bool,
    /// Exit non-zero if the tree-wide report contains a high-severity conflict.
    pub fail_on_high: bool,
}

// ── Public entry point ────────────────────────────────────────────────────────

pub async fn run(defs: &std::path::Path, path_filter: Option<&str>, opts: &Opts) -> anyhow::Result<()> {
    if !(opts.tree || opts.deep) {
        if opts.full || opts.fail_on_high {
            return Err(anyhow!("--full and --fail-on only apply with --tree or --deep"));
        }
        return run_per_definition(defs, path_filter).await;
    }

    // Fail before any network call, with a distinct exit code.
    if std::env::var("ANTHROPIC_API_KEY").map_or(true, |k| k.is_empty()) {
        eprintln!("error: the tree-wide sweep needs ANTHROPIC_API_KEY, which is not set");
        std::process::exit(EXIT_MISSING_KEY);
    }

    let per_definition = if opts.deep {
        Some(run_per_definition(defs, path_filter).await)
    } else {
        None
    };
    run_tree(defs, path_filter, opts).await?;
    match per_definition {
        Some(result) => result,
        None => Ok(()),
    }
}

async fn run_tree(defs: &std::path::Path, path_filter: Option<&str>, opts: &Opts) -> anyhow::Result<()> {
    let tree = fondament_core::tree::DefinitionTree::load(defs)?;
    let selected = tree
        .all()
        .filter(|def| path_filter.is_none_or(|f| def.id.starts_with(f)));
    let summary_opts = if opts.full { SummaryOptions::full() } else { SummaryOptions::truncated() };
    let summary = build_tree_summary(selected, &summary_opts);

    if summary.included == 0 {
        eprintln!("no definitions matched; nothing to sweep");
        return Ok(());
    }
    if summary.omitted > 0 || summary.contexts_truncated > 0 {
        eprintln!(
            "note: summary truncated ({} definition(s) omitted, {} context(s) cut); use --full for more",
            summary.omitted, summary.contexts_truncated
        );
    }

    let outcome = match run_sweep_with_usage(&summary.text).await {
        Ok(outcome) => outcome,
        Err(SweepError::MissingApiKey) => {
            eprintln!("error: ANTHROPIC_API_KEY is not set");
            std::process::exit(EXIT_MISSING_KEY);
        }
        Err(e) => return Err(anyhow!("tree-wide sweep failed: {e}")),
    };

    let report = outcome.report;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", format_report(&report));
    }
    // stderr, so `--json` stdout stays pure JSON.
    if let Some(usage) = outcome.usage {
        eprintln!("tokens: {} in, {} out", usage.input_tokens, usage.output_tokens);
    }

    let high = high_severity_count(&report);
    if opts.fail_on_high && high > 0 {
        Err(anyhow!("{} high-severity conflict(s) in tree-wide sweep", high))
    } else {
        Ok(())
    }
}

pub fn high_severity_count(report: &SweepReport) -> usize {
    report.conflicts.iter().filter(|c| c.severity == "high").count()
}

/// Human-readable rendering of a tree-wide report.
pub fn format_report(report: &SweepReport) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Tree-wide sweep: {} conflict(s), {} convergence opportunity(ies)",
        report.conflicts.len(),
        report.convergence.len()
    );
    for c in &report.conflicts {
        let mark = if c.severity == "high" { "✗" } else { "⚠" };
        let _ = writeln!(out, "{mark} [{}] {} ({}) — {}", c.severity, c.id, c.kind, c.description);
        if !c.layers.is_empty() {
            let _ = writeln!(out, "    layers: {}", c.layers.join(", "));
        }
        let _ = writeln!(out, "    resolution: {}", c.resolution);
    }
    for v in &report.convergence {
        let _ = writeln!(out, "~ {} — {} → {}", v.id, v.description, v.suggestion);
    }
    out
}

// ── Per-definition check (the default `fondament sweep`) ──────────────────────

async fn run_per_definition(defs: &std::path::Path, path_filter: Option<&str>) -> anyhow::Result<()> {
    let tree = fondament_core::tree::DefinitionTree::load(defs)?;

    let entries: Vec<&fondament_core::definition::DefinitionFile> = tree
        .all()
        .filter(|def| {
            if let Some(filter) = path_filter {
                def.id.starts_with(filter)
            } else {
                true
            }
        })
        .collect();

    let mut results: Vec<(String, AssessResult)> = Vec::new();

    for def in &entries {
        let context = match &def.context {
            Some(ctx) if !ctx.trim().is_empty() => ctx.as_str(),
            _ => continue,
        };

        let result = assess_definition(&def.id, &def.kind, context).await?;
        results.push((def.id.clone(), result));
    }

    for (id, result) in &results {
        let prefix = verdict_prefix(&result.verdict);
        if result.verdict == "invalid" {
            eprintln!("{} {} — {}", prefix, id, result.reason);
        } else if result.verdict == "warning" {
            println!("{} {} — {}", prefix, id, result.reason);
        } else {
            println!("{} {}", prefix, id);
        }
    }

    let invalid_count = count_invalids(&results);
    if invalid_count > 0 {
        Err(anyhow!("{} definition(s) failed semantic lint", invalid_count))
    } else {
        Ok(())
    }
}

// ── Verdict helpers ───────────────────────────────────────────────────────────

pub fn verdict_prefix(verdict: &str) -> &'static str {
    match verdict {
        "valid" => "✓",
        "warning" => "⚠",
        _ => "✗",
    }
}

pub fn count_invalids(results: &[(String, AssessResult)]) -> usize {
    results.iter().filter(|(_, r)| r.verdict == "invalid").count()
}

// ── API types & call ──────────────────────────────────────────────────────────

#[derive(Debug, serde::Deserialize)]
pub struct AssessResult {
    pub verdict: String, // "valid" | "warning" | "invalid"
    pub reason: String,
}

async fn assess_definition(id: &str, kind: &str, context: &str) -> anyhow::Result<AssessResult> {
    let api_key = std::env::var("ANTHROPIC_API_KEY").ok();
    let xai_key = std::env::var("XAI_API_KEY").ok();

    let model = if xai_key.is_some() { "grok-3" } else { "claude-sonnet-4-6" };

    let prompt = format!(
        "You are reviewing an agent definition file for semantic consistency.\n\n\
         Kind: {kind}\n\
         ID: {id}\n\
         Context:\n{context}\n\n\
         Does this context actually match what is claimed? A \"{kind}\" definition with id \"{id}\" should focus on that exact topic.\n\n\
         Respond ONLY with a JSON object, no markdown:\n\
         {{\"verdict\": \"valid\"|\"warning\"|\"invalid\", \"reason\": \"one sentence\"}}\n\
         - valid: context clearly matches the declared kind and id\n\
         - warning: context is related but has drift or gaps from the claimed focus\n\
         - invalid: context clearly doesn't match the kind/id claim"
    );

    let client = reqwest::Client::new();
    let resp = if model.starts_with("grok") || model.starts_with("xai") {
        let key = xai_key.ok_or_else(|| anyhow::anyhow!("XAI_API_KEY not set"))?;
        client
            .post("https://api.x.ai/v1/chat/completions")
            .header("Authorization", format!("Bearer {}", key))
            .header("Content-Type", "application/json")
            .json(&serde_json::json!({
                "model": model,
                "max_tokens": 256,
                "messages": [{"role": "user", "content": prompt}]
            }))
            .send()
            .await?
            .error_for_status()?
    } else {
        let key = api_key.ok_or_else(|| anyhow::anyhow!("ANTHROPIC_API_KEY not set"))?;
        let base = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_else(|_| "https://api.anthropic.com".into());
        client
            .post(format!("{}/v1/messages", base.trim_end_matches('/')))
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .json(&serde_json::json!({
                "model": model,
                "max_tokens": 256,
                "messages": [{"role": "user", "content": prompt}]
            }))
            .send()
            .await?
            .error_for_status()?
    };

    let json: serde_json::Value = resp.json().await?;
    let text = if model.starts_with("grok") || model.starts_with("xai") {
        json["choices"][0]["message"]["content"].as_str()
            .ok_or_else(|| anyhow::anyhow!("empty response from Grok"))?
    } else {
        json["content"]
            .as_array()
            .and_then(|blocks| blocks.iter().find(|b| b["type"].as_str() == Some("text")))
            .and_then(|b| b["text"].as_str())
            .ok_or_else(|| anyhow::anyhow!("empty response from Claude"))?
    };

    let result: AssessResult = serde_json::from_str(text.trim())
        .map_err(|e| anyhow::anyhow!("could not parse assessment JSON '{}': {}", text, e))?;
    Ok(result)
}

// ── Unit tests ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_prefix_valid() {
        assert_eq!(verdict_prefix("valid"), "✓");
    }

    #[test]
    fn verdict_prefix_warning() {
        assert_eq!(verdict_prefix("warning"), "⚠");
    }

    #[test]
    fn verdict_prefix_invalid() {
        assert_eq!(verdict_prefix("invalid"), "✗");
    }

    fn sample_report() -> SweepReport {
        use fondament_core::lint::sweep::{ConvergenceOpportunity, SweepConflict};
        SweepReport {
            conflicts: vec![
                SweepConflict {
                    id: "c1".into(),
                    severity: "high".into(),
                    kind: "access_control".into(),
                    description: "role grants what org policy forbids".into(),
                    layers: vec!["org".into(), "role".into()],
                    resolution: "requires_human".into(),
                },
                SweepConflict {
                    id: "c2".into(),
                    severity: "low".into(),
                    kind: "goal_overlap".into(),
                    description: "overlapping goals".into(),
                    layers: vec![],
                    resolution: "suggested_merge".into(),
                },
            ],
            convergence: vec![ConvergenceOpportunity {
                id: "v1".into(),
                description: "two disciplines overlap".into(),
                suggestion: "extract a shared one".into(),
            }],
        }
    }

    #[test]
    fn format_report_lists_conflicts_and_convergence() {
        let out = format_report(&sample_report());
        assert!(out.starts_with("Tree-wide sweep: 2 conflict(s), 1 convergence opportunity(ies)\n"));
        assert!(out.contains("✗ [high] c1 (access_control) — role grants what org policy forbids"));
        assert!(out.contains("    layers: org, role"));
        assert!(out.contains("⚠ [low] c2 (goal_overlap)"));
        assert!(!out.contains("layers: \n"), "empty layers line must be omitted");
        assert!(out.contains("~ v1 — two disciplines overlap → extract a shared one"));
    }

    #[test]
    fn format_report_empty() {
        let out = format_report(&SweepReport::default());
        assert_eq!(out, "Tree-wide sweep: 0 conflict(s), 0 convergence opportunity(ies)\n");
    }

    #[test]
    fn high_severity_count_counts_only_high() {
        assert_eq!(high_severity_count(&sample_report()), 1);
        assert_eq!(high_severity_count(&SweepReport::default()), 0);
    }

    #[test]
    fn count_invalids_returns_correct_count() {
        let results = vec![
            (
                "disciplines/a".to_string(),
                AssessResult {
                    verdict: "valid".into(),
                    reason: "".into(),
                },
            ),
            (
                "disciplines/b".to_string(),
                AssessResult {
                    verdict: "invalid".into(),
                    reason: "wrong".into(),
                },
            ),
            (
                "disciplines/c".to_string(),
                AssessResult {
                    verdict: "warning".into(),
                    reason: "drift".into(),
                },
            ),
        ];
        assert_eq!(count_invalids(&results), 1);
    }
}
