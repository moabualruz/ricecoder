//! Parse-and-dispatch tests: argv goes through clap and `CommandRouter::execute`.

use std::sync::Once;

use clap::{error::ErrorKind, Parser};
use ricecoder_cli::{
    router::{
        Cli, Commands, ComplianceSubcommand, CustomSubcommand, HooksSubcommand, McpSubcommand,
        ProvidersSubcommand, SessionsSubcommand,
    },
    CliError, CommandRouter,
};
use serial_test::serial;
use tempfile::TempDir;

fn parse(args: &[&str]) -> Cli {
    let mut argv = vec!["rice"];
    argv.extend_from_slice(args);
    Cli::try_parse_from(argv).unwrap_or_else(|e| panic!("{args:?}: {e}"))
}

fn parse_err(args: &[&str]) -> ErrorKind {
    let mut argv = vec!["rice"];
    argv.extend_from_slice(args);
    Cli::try_parse_from(argv).unwrap_err().kind()
}

async fn run(args: &[&str]) -> Result<(), CliError> {
    CommandRouter::execute(&parse(args)).await
}

fn init_di() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = ricecoder_cli::di::initialize_di_container();
    });
}

struct Home {
    _dir: TempDir,
    prev: Option<String>,
}

impl Home {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let prev = std::env::var("RICECODER_HOME").ok();
        std::env::set_var("RICECODER_HOME", dir.path());
        Home { _dir: dir, prev }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var("RICECODER_HOME", v),
            None => std::env::remove_var("RICECODER_HOME"),
        }
    }
}

#[test]
fn parse_errors_have_expected_kinds() {
    assert_eq!(parse_err(&["bogus"]), ErrorKind::InvalidSubcommand);
    assert_eq!(parse_err(&["gen"]), ErrorKind::MissingRequiredArgument);
    assert_eq!(parse_err(&["--help"]), ErrorKind::DisplayHelp);
    assert_eq!(parse_err(&["--version"]), ErrorKind::DisplayVersion);
    assert_eq!(parse_err(&["help", "--nope"]), ErrorKind::UnknownArgument);
    assert_eq!(
        parse_err(&["lsp", "--port", "notanumber"]),
        ErrorKind::ValueValidation
    );
}

#[test]
fn init_flags_parse_with_defaults() {
    match parse(&["init", "--model", "m", "--force", "-i"]).command {
        Some(Commands::Init {
            path,
            interactive,
            provider,
            model,
            force,
        }) => {
            assert_eq!(path, None);
            assert!(interactive && force);
            assert_eq!(provider, "zen");
            assert_eq!(model.as_deref(), Some("m"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn lsp_defaults_and_overrides() {
    match parse(&["lsp"]).command {
        Some(Commands::Lsp {
            log_level,
            port,
            debug,
        }) => {
            assert_eq!(log_level.as_deref(), Some("info"));
            assert_eq!(port, None);
            assert!(!debug);
        }
        other => panic!("{other:?}"),
    }
    match parse(&["lsp", "-l", "trace", "-p", "9257", "--debug"]).command {
        Some(Commands::Lsp {
            log_level,
            port,
            debug,
        }) => {
            assert_eq!(log_level.as_deref(), Some("trace"));
            assert_eq!(port, Some(9257));
            assert!(debug);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn nested_subcommands_parse() {
    assert!(matches!(
        parse(&["mcp", "add", "fs", "npx", "--", "-y", "srv"]).command,
        Some(Commands::Mcp { action: Some(McpSubcommand::Add { name, command, args }) })
            if name == "fs" && command == "npx" && args == ["-y", "srv"]
    ));
    assert!(matches!(
        parse(&["mcp", "execute", "git", "status", "{}"]).command,
        Some(Commands::Mcp { action: Some(McpSubcommand::Execute { server, tool, parameters }) })
            if server == "git" && tool == "status" && parameters == "{}"
    ));
    assert!(matches!(
        parse(&["sessions", "share", "--expires-in", "60", "--no-history"]).command,
        Some(Commands::Sessions {
            action: Some(SessionsSubcommand::Share {
                expires_in: Some(60),
                no_history: true,
                no_context: false
            })
        })
    ));
    assert!(matches!(
        parse(&["sessions", "rename", "1", "new"]).command,
        Some(Commands::Sessions { action: Some(SessionsSubcommand::Rename { id, name }) })
            if id == "1" && name == "new"
    ));
    assert!(matches!(
        parse(&["providers", "models", "openai", "-f", "free"]).command,
        Some(Commands::Providers { action: Some(ProvidersSubcommand::Models { provider_id: Some(p), filter: Some(f) }) })
            if p == "openai" && f == "free"
    ));
    assert!(matches!(
        parse(&["custom", "run", "greet", "-x", "--y"]).command,
        Some(Commands::Custom { action: Some(CustomSubcommand::Run { name, args }) })
            if name == "greet" && args == ["-x", "--y"]
    ));
    assert!(matches!(
        parse(&["hooks", "inspect", "h1", "--format", "json"]).command,
        Some(Commands::Hooks { action: Some(HooksSubcommand::Inspect { id, format: Some(f) }) })
            if id == "h1" && f == "json"
    ));
    assert!(matches!(
        parse(&["compliance", "check", "gdpr"]).command,
        Some(Commands::Compliance { action: Some(ComplianceSubcommand::Check { standard }) })
            if standard == "gdpr"
    ));
}

#[test]
fn global_flags_work_after_subcommand() {
    let cli = parse(&["help", "-v", "--dry-run"]);
    assert!(cli.verbose && cli.dry_run && !cli.quiet);
    assert!(parse(&["gen", "spec.md", "-q"]).quiet);
}

#[test]
fn find_similar_matches_by_first_letter() {
    assert_eq!(CommandRouter::find_similar("cat").as_deref(), Some("chat"));
    assert_eq!(CommandRouter::find_similar("i").as_deref(), Some("init"));
    assert_eq!(CommandRouter::find_similar("zzz"), None);
}

#[tokio::test]
async fn help_and_stub_commands_dispatch() {
    run(&["help"]).await.unwrap();
    run(&["help", "init"]).await.unwrap();
    run(&["refactor", "src/lib.rs"]).await.unwrap();
    run(&["review", "src/lib.rs"]).await.unwrap();
    run(&["sessions", "create", "ok-name"]).await.unwrap();
    run(&["sessions", "list"]).await.unwrap();
    run(&["sessions", "share", "--no-context"]).await.unwrap();
    run(&["hooks"]).await.unwrap();
    run(&["hooks", "list", "--format", "json"]).await.unwrap();
}

#[tokio::test]
async fn invalid_session_name_surfaces_from_dispatch() {
    let err = run(&["sessions", "create", "bad name"]).await.unwrap_err();
    assert!(err.to_string().contains("alphanumeric"));
}

#[tokio::test]
async fn hooks_unknown_id_fails_through_dispatch() {
    let err = run(&["hooks", "enable", "ghost"]).await.unwrap_err();
    assert!(err.to_string().contains("Hook command failed"));
}

#[tokio::test]
async fn gen_dispatch_reads_the_spec() {
    let dir = TempDir::new().unwrap();
    let spec = dir.path().join("s.md");
    std::fs::write(&spec, "# spec").unwrap();
    run(&["gen", spec.to_str().unwrap()]).await.unwrap();
    let err = run(&["gen", dir.path().join("missing.md").to_str().unwrap()])
        .await
        .unwrap_err();
    assert!(matches!(err, CliError::InvalidArgument { .. }));
}

#[tokio::test]
async fn init_dispatch_creates_project() {
    let dir = TempDir::new().unwrap();
    run(&[
        "init",
        dir.path().to_str().unwrap(),
        "--provider",
        "openai",
        "--model",
        "gpt-x",
    ])
    .await
    .unwrap();
    let cfg = std::fs::read_to_string(dir.path().join(".agent/ricecoder.toml")).unwrap();
    assert!(cfg.contains("default = \"openai\""));
    assert!(cfg.contains("model = \"gpt-x\""));
}

#[tokio::test]
async fn compliance_dispatch_maps_standards() {
    run(&["compliance"]).await.unwrap();
    for std in ["soc2", "GDPR", "hipaa"] {
        run(&["compliance", "report", std]).await.unwrap();
        run(&["compliance", "check", std]).await.unwrap();
    }
    run(&["compliance", "validate"]).await.unwrap();
    run(&["compliance", "docs"]).await.unwrap();
    run(&["compliance", "monitor"]).await.unwrap();
    for sub in ["report", "check"] {
        let err = run(&["compliance", sub, "pci"]).await.unwrap_err();
        assert!(
            matches!(&err, CliError::InvalidArgument { message } if message == "Unknown compliance standard: pci")
        );
    }
}

#[tokio::test]
async fn completions_dispatch_validates_shell() {
    run(&["completions", "bash"]).await.unwrap();
    let err = run(&["completions", "nushell"]).await.unwrap_err();
    assert!(matches!(&err, CliError::Internal(m) if m == "Unknown shell: nushell"));
}

#[tokio::test]
async fn mcp_execute_rejects_invalid_json_before_touching_config() {
    let err = run(&["mcp", "execute", "srv", "tool", "{not json"])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Invalid JSON parameters"));
}

#[tokio::test]
async fn providers_dispatch_reaches_use_cases() {
    init_di();
    run(&["providers"]).await.unwrap();
    run(&["providers", "list"]).await.unwrap();
    run(&["providers", "models", "ghost", "--filter", "free"])
        .await
        .unwrap();
    let err = run(&["providers", "switch", "ghost"]).await.unwrap_err();
    assert!(err.to_string().contains("Failed to switch provider"));
}

#[tokio::test]
#[serial(home)]
async fn config_and_custom_dispatch_use_isolated_home() {
    let _h = Home::new();
    run(&["config"]).await.unwrap();
    run(&["config", "set", "defaults.model", "m1"])
        .await
        .unwrap();
    run(&["config", "get", "defaults.model"]).await.unwrap();
    let err = run(&["config", "set", "nope", "1"]).await.unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    run(&["custom"]).await.unwrap();
    run(&["custom", "search", "anything"]).await.unwrap();
    let err = run(&["custom", "info", "ghost"]).await.unwrap_err();
    assert!(matches!(err, CliError::Internal(_)));
    let err = run(&["custom", "run", "ghost"]).await.unwrap_err();
    assert!(matches!(err, CliError::Internal(_)));
    let err = run(&["custom", "load", "/definitely/not/here.json"])
        .await
        .unwrap_err();
    assert!(matches!(err, CliError::Internal(_)));
}

#[test]
fn find_similar_handles_empty_and_multibyte_input() {
    assert_eq!(CommandRouter::find_similar(""), None);
    assert_eq!(CommandRouter::find_similar("éclair"), None);
}
