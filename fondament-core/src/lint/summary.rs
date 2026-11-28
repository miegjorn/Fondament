// Renders a definition tree into a bounded-size text summary for the
// tree-wide semantic sweep (`lint::sweep::run_sweep`). Pure and deterministic:
// definitions are sorted by id, so the same tree always yields the same text.

use std::fmt::Write;

use crate::definition::DefinitionFile;

#[derive(Debug, Clone)]
pub struct SummaryOptions {
    /// Max characters of each definition's `context` to include.
    pub max_context_chars: usize,
    /// Max size of the whole summary in bytes. Definitions that do not fit are omitted.
    pub max_total_bytes: usize,
}

impl SummaryOptions {
    /// Default: first 600 characters of each context, ~120 KB overall.
    pub fn truncated() -> Self {
        Self { max_context_chars: 600, max_total_bytes: 120_000 }
    }

    /// Whole contexts, ~600 KB overall.
    pub fn full() -> Self {
        Self { max_context_chars: usize::MAX, max_total_bytes: 600_000 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSummary {
    pub text: String,
    /// Definitions rendered into `text`.
    pub included: usize,
    /// Definitions left out because the size budget was reached.
    pub omitted: usize,
    /// Included definitions whose context was cut to `max_context_chars`.
    pub contexts_truncated: usize,
}

pub fn build_tree_summary<'a>(
    defs: impl IntoIterator<Item = &'a DefinitionFile>,
    opts: &SummaryOptions,
) -> TreeSummary {
    let mut defs: Vec<&DefinitionFile> = defs.into_iter().collect();
    defs.sort_by(|a, b| a.id.cmp(&b.id));

    let mut text = String::new();
    let mut included = 0;
    let mut contexts_truncated = 0;

    for def in &defs {
        let (block, cut) = render(def, opts.max_context_chars);
        // Always include at least one definition, even if it alone exceeds the budget.
        if included > 0 && text.len() + block.len() > opts.max_total_bytes {
            break;
        }
        text.push_str(&block);
        included += 1;
        if cut {
            contexts_truncated += 1;
        }
    }

    let omitted = defs.len() - included;
    if omitted > 0 {
        let _ = writeln!(text, "[{omitted} more definition(s) omitted: size budget reached]");
    }

    TreeSummary { text, included, omitted, contexts_truncated }
}

fn render(def: &DefinitionFile, max_context_chars: usize) -> (String, bool) {
    let mut s = format!("## {} (kind: {}", def.id, def.kind);
    if let Some(v) = &def.version {
        let _ = write!(s, ", version: {v}");
    }
    if let Some(c) = &def.component {
        let _ = write!(s, ", component: {c}");
    }
    if let Some(m) = &def.default_model {
        let _ = write!(s, ", model: {}", m.0);
    }
    s.push_str(")\n");

    if !def.extends.is_empty() {
        let _ = writeln!(s, "extends: {}", def.extends.join(", "));
    }

    let tools: Vec<&str> = def
        .tools
        .always_on
        .iter()
        .chain(def.tools.jit.iter())
        .map(|t| t.id.as_str())
        .collect();
    if !tools.is_empty() {
        let _ = writeln!(s, "tools: {}", tools.join(", "));
    }

    let mut cut = false;
    if let Some(ctx) = &def.context {
        let ctx = ctx.trim();
        if !ctx.is_empty() {
            let (shown, was_cut) = truncate_chars(ctx, max_context_chars);
            s.push_str("context:\n");
            s.push_str(shown);
            s.push('\n');
            if was_cut {
                s.push_str("[context truncated]\n");
                cut = true;
            }
        }
    }
    s.push('\n');
    (s, cut)
}

fn truncate_chars(s: &str, max: usize) -> (&str, bool) {
    match s.char_indices().nth(max) {
        Some((idx, _)) => (&s[..idx], true),
        None => (s, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(yaml: &str) -> DefinitionFile {
        serde_yaml::from_str(yaml).expect("fixture parses")
    }

    fn long_ctx(n: usize) -> String {
        format!("id: roles/long\nkind: role\ncontext: |\n  {}\n", "x".repeat(n))
    }

    #[test]
    fn includes_header_fields_extends_tools_and_context() {
        let d = def(
            "id: fondament/nervi-agent\nversion: \"1.2.0\"\nkind: component-agent\ncomponent: nervi\n\
             default_model: claude-sonnet-4-6\nextends: [disciplines/a, disciplines/b]\n\
             tools:\n  always_on:\n    - id: matrix-send\n      kind: mcp\n  jit:\n    - id: farga-read\n      kind: mcp\n\
             context: |\n  You are the Nervi agent.\n",
        );
        let s = build_tree_summary([&d], &SummaryOptions::truncated());
        assert!(s.text.contains("## fondament/nervi-agent (kind: component-agent, version: 1.2.0, component: nervi, model: claude-sonnet-4-6)"));
        assert!(s.text.contains("extends: disciplines/a, disciplines/b"));
        assert!(s.text.contains("tools: matrix-send, farga-read"));
        assert!(s.text.contains("You are the Nervi agent."));
        assert_eq!((s.included, s.omitted, s.contexts_truncated), (1, 0, 0));
    }

    #[test]
    fn output_is_sorted_by_id_regardless_of_input_order() {
        let a = def("id: a/one\nkind: role\n");
        let b = def("id: b/two\nkind: role\n");
        let fwd = build_tree_summary([&a, &b], &SummaryOptions::truncated());
        let rev = build_tree_summary([&b, &a], &SummaryOptions::truncated());
        assert_eq!(fwd, rev);
        assert!(fwd.text.find("a/one").unwrap() < fwd.text.find("b/two").unwrap());
    }

    #[test]
    fn long_context_is_truncated_with_marker() {
        let d = def(&long_ctx(2000));
        let opts = SummaryOptions { max_context_chars: 100, max_total_bytes: 10_000 };
        let s = build_tree_summary([&d], &opts);
        assert!(s.text.contains("[context truncated]"));
        assert_eq!(s.contexts_truncated, 1);
        assert!(s.text.len() < 400);
    }

    #[test]
    fn full_mode_keeps_whole_context() {
        let d = def(&long_ctx(2000));
        let s = build_tree_summary([&d], &SummaryOptions::full());
        assert!(!s.text.contains("[context truncated]"));
        assert!(s.text.contains(&"x".repeat(2000)));
    }

    #[test]
    fn truncation_respects_char_boundaries() {
        let d = def("id: a\nkind: role\ncontext: |\n  ééééééééé\n");
        let opts = SummaryOptions { max_context_chars: 3, max_total_bytes: 10_000 };
        let s = build_tree_summary([&d], &opts);
        assert!(s.text.contains("ééé\n[context truncated]"));
    }

    #[test]
    fn size_budget_omits_later_definitions_and_says_so() {
        let defs: Vec<DefinitionFile> =
            (0..5).map(|i| def(&format!("id: r/d{i}\nkind: role\ncontext: |\n  {}\n", "y".repeat(300)))).collect();
        let opts = SummaryOptions { max_context_chars: 1000, max_total_bytes: 800 };
        let s = build_tree_summary(defs.iter(), &opts);
        assert!(s.included >= 1 && s.included < 5);
        assert_eq!(s.included + s.omitted, 5);
        assert!(s.text.contains("omitted: size budget reached"));
        assert!(s.text.contains("r/d0"));
    }

    #[test]
    fn always_includes_first_definition_even_over_budget() {
        let d = def(&long_ctx(1000));
        let opts = SummaryOptions { max_context_chars: 1000, max_total_bytes: 10 };
        let s = build_tree_summary([&d], &opts);
        assert_eq!((s.included, s.omitted), (1, 0));
    }

    #[test]
    fn empty_input_gives_empty_summary() {
        let s = build_tree_summary(std::iter::empty(), &SummaryOptions::truncated());
        assert_eq!((s.text.as_str(), s.included, s.omitted), ("", 0, 0));
    }
}
