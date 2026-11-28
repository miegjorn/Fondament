mod commands;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "fondament", about = "Fondament agent primitive CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Check { path: Option<String> },
    Resolve { address: String, #[arg(long)] project: Option<String>, #[arg(long)] farga_url: Option<String> },
    Scaffold { kind: String, name: String },
    Graph,
    /// Semantic sweep. Default: per-definition check. --tree: tree-wide report only.
    /// --deep: per-definition check, then the tree-wide report.
    Sweep {
        path: Option<String>,
        #[arg(long, conflicts_with = "deep")]
        tree: bool,
        #[arg(long)]
        deep: bool,
        /// Include whole definition contexts in the tree summary (more tokens).
        #[arg(long)]
        full: bool,
        /// Print the tree-wide report as JSON.
        #[arg(long, requires = "tree")]
        json: bool,
        /// Exit non-zero when the tree-wide report contains a conflict of this severity.
        #[arg(long, value_name = "LEVEL", value_parser = ["high"])]
        fail_on: Option<String>,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let defs = std::path::Path::new("definitions");

    match cli.command {
        Commands::Check { path } => commands::check::run(defs, path.as_deref()).await,
        Commands::Resolve { address, farga_url, .. } => commands::resolve::run(defs, &address, farga_url.as_deref()).await,
        Commands::Scaffold { kind, name } => commands::scaffold::run(&kind, &name).await,
        Commands::Graph => commands::graph::run(defs).await,
        Commands::Sweep { path, tree, deep, full, json, fail_on } => {
            let opts = commands::sweep::Opts { tree, deep, full, json, fail_on_high: fail_on.is_some() };
            commands::sweep::run(defs, path.as_deref(), &opts).await
        }
    }
}
