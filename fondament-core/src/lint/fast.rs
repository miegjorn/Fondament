use crate::tree::DefinitionTree;

#[derive(Debug)]
pub enum LintResult {
    Pass(String),
    Fail { id: String, rule: String, message: String },
    Warn { id: String, rule: String, message: String },
}

pub fn run_fast(tree: &DefinitionTree) -> Vec<LintResult> {
    let mut results = Vec::new();

    for def in tree.all() {
        // Rule: every `skills:` id must resolve to a Fondament skill definition. Skills that
        // live outside Fondament belong under `external_skills:`, which resolvers skip.
        for skill in &def.skills {
            match tree.get(skill.id()) {
                Some(found) if found.kind == "skill" => {}
                Some(found) => results.push(LintResult::Fail {
                    id: def.id.clone(),
                    rule: "skills-resolve".into(),
                    message: format!(
                        "skills entry '{}' resolves to a definition of kind '{}', not 'skill'",
                        skill.id(),
                        found.kind
                    ),
                }),
                None => results.push(LintResult::Fail {
                    id: def.id.clone(),
                    rule: "skills-resolve".into(),
                    message: format!(
                        "skills entry '{}' is not a Fondament skill definition; if it is a plugin or \
                         third-party skill, list it under external_skills",
                        skill.id()
                    ),
                }),
            }
        }

        // Rule: an `external_skills:` id must not name a Fondament skill (it would be skipped).
        for skill in &def.external_skills {
            if tree.get(skill.id()).is_some_and(|d| d.kind == "skill") {
                results.push(LintResult::Fail {
                    id: def.id.clone(),
                    rule: "external-skills-not-fondament".into(),
                    message: format!(
                        "external_skills entry '{}' is a Fondament skill; list it under skills",
                        skill.id()
                    ),
                });
            }
        }

        // Rule: model ID must be a known Claude model
        if let Some(model) = &def.default_model {
            if !model.is_valid() {
                results.push(LintResult::Fail {
                    id: def.id.clone(),
                    rule: "valid-model-id".into(),
                    message: format!("unknown model '{}'; expected claude-*, grok*, gpt-*, o1/o3/o4-*, gemini-*, qwen-*, or <provider>:<model>", model.0),
                });
                continue;
            }
        }

        // Rule: extends must reference existing IDs
        for parent in &def.extends {
            if tree.get(parent).is_none() {
                results.push(LintResult::Fail {
                    id: def.id.clone(),
                    rule: "extends-exists".into(),
                    message: format!("extends '{}' not found in tree", parent),
                });
            }
        }

        // Rule: context should not be empty for discipline/practice/role
        if matches!(def.kind.as_str(), "discipline" | "practice" | "role") && !def.modifier
            && def.context.as_deref().is_none_or(str::is_empty) {
                results.push(LintResult::Warn {
                    id: def.id.clone(),
                    rule: "non-empty-context".into(),
                    message: "context is empty — agent will have no domain expertise".into(),
                });
            }

        // Rules for project-composition kind
        if def.kind == "project-composition" {
            if def.name.as_deref().is_none_or(str::is_empty) {
                results.push(LintResult::Fail {
                    id: def.id.clone(),
                    rule: "project-name-present".into(),
                    message: "project-composition must have a non-empty 'name' field".into(),
                });
                continue;
            }

            if def.parts.is_empty() {
                results.push(LintResult::Fail {
                    id: def.id.clone(),
                    rule: "project-parts-present".into(),
                    message: "project-composition must have at least one entry in 'parts'".into(),
                });
                continue;
            }

            if def.model.as_deref().is_none_or(str::is_empty) {
                results.push(LintResult::Fail {
                    id: def.id.clone(),
                    rule: "project-model-present".into(),
                    message: "project-composition must have a non-empty 'model' field".into(),
                });
                continue;
            }

            // Validate each farga-sourced part has a project field
            let mut farga_ok = true;
            for part in &def.parts {
                let source = part.get("source").and_then(|v| v.as_str());
                if source == Some("farga") {
                    let project = part.get("project").and_then(|v| v.as_str());
                    if project.is_none_or(str::is_empty) {
                        results.push(LintResult::Fail {
                            id: def.id.clone(),
                            rule: "farga-project-set".into(),
                            message: "part with source: farga must have a non-empty 'project' field".into(),
                        });
                        farga_ok = false;
                        break;
                    }
                }
            }
            if !farga_ok { continue; }
        }

        results.push(LintResult::Pass(def.id.clone()));
    }

    results
}
