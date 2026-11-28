//! The lean discussion-seat role (#55) must resolve from the real definitions tree,
//! take builder/adversarial stances, and carry none of `developer`'s PR-shipping workflow.

use std::path::Path;

use async_trait::async_trait;
use fondament_core::{
    address::CompositionAddress,
    farga::{FargaReader, InitiativeContext, OrgContext, ProjectContext},
    resolver::resolve,
    tree::DefinitionTree,
};

struct MockFarga;

#[async_trait]
impl FargaReader for MockFarga {
    async fn org_layer(&self, _org: &str) -> fondament_core::error::Result<OrgContext> {
        Ok(OrgContext { content: "".into() })
    }
    async fn initiative_layer(&self, _org: &str) -> fondament_core::error::Result<Vec<InitiativeContext>> {
        Ok(vec![])
    }
    async fn project_layer(&self, _project: &str) -> fondament_core::error::Result<ProjectContext> {
        Ok(ProjectContext { content: "".into() })
    }
    async fn component_layer(&self, _project: &str, _path: &str) -> fondament_core::error::Result<ProjectContext> {
        Ok(ProjectContext { content: "".into() })
    }
}

fn real_tree() -> DefinitionTree {
    let defs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../definitions");
    DefinitionTree::load(&defs).expect("real definitions load")
}

async fn prompt_for(address: &str) -> String {
    let address: CompositionAddress = address.parse().unwrap();
    resolve(&address, &real_tree(), &MockFarga, "acme").await.unwrap().system_prompt
}

/// Phrases that belong to `developer`'s shipping workflow and must not leak into a seat.
const SHIPPING_WORKFLOW: &[&str] = &[
    "gh pr",
    "draft",
    "adversarial-reviewer",
    "update_component_todo",
    "TDD first",
    "gh pr checks",
    "Docs-in-sync",
];

#[tokio::test]
async fn resolves_with_judgement_text_and_model() {
    let address: CompositionAddress = "fondament/discussion-engineer".parse().unwrap();
    let agent = resolve(&address, &real_tree(), &MockFarga, "acme").await.unwrap();
    assert!(agent.system_prompt.contains("senior software engineer's judgement"));
    assert!(agent.system_prompt.contains("Prefer simple solutions over clever ones"));
    assert_eq!(agent.default_model.0, "claude-sonnet-4-6");
}

#[tokio::test]
async fn carries_none_of_the_pr_shipping_workflow() {
    let prompt = prompt_for("fondament/discussion-engineer").await;
    for phrase in SHIPPING_WORKFLOW {
        assert!(!prompt.contains(phrase), "discussion-engineer must not contain {phrase:?}");
    }
}

#[tokio::test]
async fn sanity_developer_does_contain_the_workflow() {
    // Guards the test above: if developer ever loses these phrases, the list is stale.
    let prompt = prompt_for("fondament/developer").await;
    assert!(SHIPPING_WORKFLOW.iter().any(|p| prompt.contains(p)));
}

#[tokio::test]
async fn adversarial_stance_is_appended_last() {
    let plain = prompt_for("fondament/discussion-engineer").await;
    let adversarial = prompt_for("fondament/discussion-engineer+adversarial").await;
    let stance = "Challenge every assumption";
    assert!(!plain.contains(stance));
    assert!(adversarial.contains(stance));
    assert!(adversarial.find("judgement").unwrap() < adversarial.find(stance).unwrap());
}

#[tokio::test]
async fn builder_stance_resolves() {
    let prompt = prompt_for("fondament/discussion-engineer+builder").await;
    assert!(prompt.contains("Construct solutions"));
}

#[test]
fn has_no_tools() {
    let tree = real_tree();
    let def = tree.get("fondament/discussion-engineer").expect("definition present");
    assert!(def.tools.always_on.is_empty() && def.tools.jit.is_empty());
}

#[test]
fn is_much_leaner_than_developer() {
    let tree = real_tree();
    let lean = tree.get("fondament/discussion-engineer").unwrap().context.as_deref().unwrap().len();
    let dev = tree.get("fondament/developer").unwrap().context.as_deref().unwrap().len();
    assert!(lean * 2 < dev, "lean role ({lean} bytes) should be well under half of developer ({dev})");
}
