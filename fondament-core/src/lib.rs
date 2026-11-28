pub mod address;
pub mod contribution;
pub mod definition;
pub mod error;
pub mod farga;
pub mod farga_http;
pub mod fondament;
pub mod lint;
pub mod resolver;
pub mod tools;
pub mod tree;
pub mod types;
pub mod watcher;

pub use types::ComposedPart;
pub use types::PartKind;
pub use definition::SkillRules;
pub use definition::DispatcherSkillRules;
pub use definition::InvokeAgentSkillRules;

/// Deliberate clippy::needless_bool, to prove the Rust workflow goes red. Never merge.
pub fn lint_probe(x: i32) -> bool {
    if x == 1 { true } else { false }
}
