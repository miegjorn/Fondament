use fondament_core::lint::fast::{LintResult, run_fast};
use fondament_core::tree::DefinitionTree;
use tempfile::TempDir;

fn write_def(dir: &TempDir, path: &str, content: &str) {
    let full = dir.path().join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, content).unwrap();
}

#[test]
fn valid_definition_passes_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "disciplines/valid.yaml", r#"
id: disciplines/valid
kind: discipline
default_model: claude-sonnet-4-6
context: "Valid."
tools:
  always_on: []
  jit: []
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(results.iter().all(|r| matches!(r, LintResult::Pass(_))));
}

// ── project-composition lint ──────────────────────────────────────────────────

const VALID_COMPOSITION: &str = r#"
id: fondament/projects/alpha-agent
kind: project-composition
name: "alpha-agent"
description: "Agent de projet pour Alpha"
parts:
  - role: "assistant de développement"
    source: inline
    content: |
      Tu es l'agent de projet Alpha.
  - role: context
    source: farga
    project: "alpha"
model: claude-sonnet-4-6
"#;

#[test]
fn valid_project_composition_passes_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "fondament/projects/alpha-agent.yaml", VALID_COMPOSITION);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(
        results.iter().all(|r| matches!(r, LintResult::Pass(_))),
        "valid composition must produce only Pass results, got: {:?}", results
    );
}

#[test]
fn composition_missing_name_fails_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "fondament/projects/no-name.yaml", r#"
id: fondament/projects/no-name
kind: project-composition
parts:
  - role: "dev"
    source: inline
    content: "Tu es l'agent."
model: claude-sonnet-4-6
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(
        results.iter().any(|r| matches!(r, LintResult::Fail { rule, .. } if rule == "project-name-present")),
        "missing name must trigger project-name-present failure"
    );
}

#[test]
fn composition_missing_parts_fails_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "fondament/projects/no-parts.yaml", r#"
id: fondament/projects/no-parts
kind: project-composition
name: "no-parts-agent"
model: claude-sonnet-4-6
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(
        results.iter().any(|r| matches!(r, LintResult::Fail { rule, .. } if rule == "project-parts-present")),
        "empty parts must trigger project-parts-present failure"
    );
}

#[test]
fn composition_missing_model_fails_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "fondament/projects/no-model.yaml", r#"
id: fondament/projects/no-model
kind: project-composition
name: "no-model-agent"
parts:
  - role: "dev"
    source: inline
    content: "Tu es l'agent."
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(
        results.iter().any(|r| matches!(r, LintResult::Fail { rule, .. } if rule == "project-model-present")),
        "missing model must trigger project-model-present failure"
    );
}

#[test]
fn composition_farga_part_without_project_fails_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "fondament/projects/bad-farga.yaml", r#"
id: fondament/projects/bad-farga
kind: project-composition
name: "bad-farga-agent"
parts:
  - role: context
    source: farga
model: claude-sonnet-4-6
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(
        results.iter().any(|r| matches!(r, LintResult::Fail { rule, .. } if rule == "farga-project-set")),
        "farga part without project must trigger farga-project-set failure"
    );
}

#[test]
fn invalid_model_id_fails_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "roles/bad.yaml", r#"
id: roles/bad
kind: role
default_model: totally-bogus-model
context: "Bad model."
tools:
  always_on: []
  jit: []
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(results.iter().any(|r| matches!(r, LintResult::Fail { .. })));
}

#[test]
fn grok_model_passes_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "roles/grok-dev.yaml", r#"
id: roles/grok-dev
kind: role
default_model: grok-3
context: "Grok dev role for complementary runs."
tools:
  always_on: []
  jit: []
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    // No valid-model-id failure for grok*
    assert!(!results.iter().any(|r| matches!(r, LintResult::Fail { rule, .. } if rule == "valid-model-id")));
}

#[test]
fn openai_and_qwen_models_pass_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "roles/gpt-reviewer.yaml", r#"
id: roles/gpt-reviewer
kind: role
default_model: gpt-4o
context: "OpenAI-backed reviewer role."
tools:
  always_on: []
  jit: []
"#);
    write_def(&dir, "roles/qwen-analyst.yaml", r#"
id: roles/qwen-analyst
kind: role
default_model: qwen-max
context: "Qwen-backed analyst role."
tools:
  always_on: []
  jit: []
"#);
    write_def(&dir, "roles/custom-provider.yaml", r#"
id: roles/custom-provider
kind: role
default_model: "mistral:mistral-large-latest"
context: "Generic provider:model format."
tools:
  always_on: []
  jit: []
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(!results.iter().any(|r| matches!(r, LintResult::Fail { rule, .. } if rule == "valid-model-id")));
}

#[test]
fn gemini_model_passes_lint() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "roles/gemini-analyst.yaml", r#"
id: roles/gemini-analyst
kind: role
default_model: gemini-2.5-pro
context: "Gemini-backed analyst role."
tools:
  always_on: []
  jit: []
"#);
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(!results.iter().any(|r| matches!(r, LintResult::Fail { rule, .. } if rule == "valid-model-id")));
}

// ── skills / external_skills (#67) ───────────────────────────────────────────

fn skill_def(id: &str) -> String {
    format!("id: {id}\nkind: skill\nrules:\n  prompt_constraint: \"x\"\n")
}

fn failures<'a>(results: &'a [LintResult], rule: &str) -> Vec<&'a LintResult> {
    results
        .iter()
        .filter(|r| matches!(r, LintResult::Fail { rule: r2, .. } if r2 == rule))
        .collect()
}

#[test]
fn skills_entry_that_resolves_to_a_skill_definition_passes() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "skills/caissa/real.yaml", &skill_def("caissa/real"));
    write_def(&dir, "roles/r.yaml", "id: fondament/r\nkind: role\ncontext: \"x\"\nskills:\n  - id: caissa/real\n    version: latest\n  - caissa/real\n");
    let tree = DefinitionTree::load(dir.path()).unwrap();
    assert!(failures(&run_fast(&tree), "skills-resolve").is_empty());
}

#[test]
fn skills_entry_without_a_definition_fails_and_points_at_external_skills() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "roles/r.yaml", "id: fondament/r\nkind: role\ncontext: \"x\"\nskills:\n  - id: superpowers:brainstorming\n    version: latest\n");
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    let fails = failures(&results, "skills-resolve");
    assert_eq!(fails.len(), 1);
    match fails[0] {
        LintResult::Fail { id, message, .. } => {
            assert_eq!(id, "fondament/r");
            assert!(message.contains("superpowers:brainstorming") && message.contains("external_skills"));
        }
        _ => unreachable!(),
    }
}

#[test]
fn skills_entry_resolving_to_a_non_skill_definition_fails() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "disciplines/d.yaml", "id: disciplines/d\nkind: discipline\ncontext: \"x\"\n");
    write_def(&dir, "roles/r.yaml", "id: fondament/r\nkind: role\ncontext: \"x\"\nskills:\n  - disciplines/d\n");
    let tree = DefinitionTree::load(dir.path()).unwrap();
    assert_eq!(failures(&run_fast(&tree), "skills-resolve").len(), 1);
}

#[test]
fn external_skills_are_not_checked_for_resolution() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "roles/r.yaml", "id: fondament/r\nkind: role\ncontext: \"x\"\nexternal_skills:\n  - id: superpowers:brainstorming\n    version: latest\n  - tdd-guide\n");
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let results = run_fast(&tree);
    assert!(failures(&results, "skills-resolve").is_empty());
    assert!(failures(&results, "external-skills-not-fondament").is_empty());
}

#[test]
fn external_skills_entry_naming_a_fondament_skill_fails() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "skills/caissa/real.yaml", &skill_def("caissa/real"));
    write_def(&dir, "roles/r.yaml", "id: fondament/r\nkind: role\ncontext: \"x\"\nexternal_skills:\n  - caissa/real\n");
    let tree = DefinitionTree::load(dir.path()).unwrap();
    assert_eq!(failures(&run_fast(&tree), "external-skills-not-fondament").len(), 1);
}

#[test]
fn external_skills_deserializes_and_defaults_to_empty() {
    let dir = TempDir::new().unwrap();
    write_def(&dir, "roles/a.yaml", "id: fondament/a\nkind: role\ncontext: \"x\"\nexternal_skills:\n  - id: x:y\n    version: latest\n  - z\n");
    write_def(&dir, "roles/b.yaml", "id: fondament/b\nkind: role\ncontext: \"x\"\n");
    let tree = DefinitionTree::load(dir.path()).unwrap();
    let a = tree.get("fondament/a").unwrap();
    assert_eq!(a.external_skills.iter().map(|s| s.id()).collect::<Vec<_>>(), vec!["x:y", "z"]);
    assert!(a.skills.is_empty());
    assert!(tree.get("fondament/b").unwrap().external_skills.is_empty());
}

#[test]
fn the_real_definitions_tree_has_no_unresolvable_skills() {
    // Guards the class of bug in #67: a role listing an id that Caissa would 404 on.
    let defs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../definitions");
    let tree = DefinitionTree::load(&defs).unwrap();
    let results = run_fast(&tree);
    let bad: Vec<String> = results
        .iter()
        .filter_map(|r| match r {
            LintResult::Fail { id, rule, message } if rule == "skills-resolve" || rule == "external-skills-not-fondament" => {
                Some(format!("{id}: {message}"))
            }
            _ => None,
        })
        .collect();
    assert!(bad.is_empty(), "unresolvable skills in definitions/:\n{}", bad.join("\n"));
}
