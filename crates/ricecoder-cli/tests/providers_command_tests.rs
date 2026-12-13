//! Provider command handlers against the application DI container (no providers registered).

use std::sync::Once;

use ricecoder_cli::{
    commands::{Command, ProvidersAction, ProvidersCommand},
    CliError,
};

fn init_di() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = ricecoder_cli::di::initialize_di_container();
    });
}

async fn run(action: ProvidersAction) -> Result<(), CliError> {
    init_di();
    ProvidersCommand::new(action).execute().await
}

fn err_text(r: Result<(), CliError>) -> String {
    r.unwrap_err().to_string()
}

#[test]
fn container_exposes_cli_services_after_init() {
    init_di();
    assert!(ricecoder_cli::di::get_service::<ricecoder_cli::CommandRouter>().is_some());
    assert!(ricecoder_cli::di::get_service::<ricecoder_cli::BrandingManager>().is_some());
    assert!(ricecoder_cli::di::get_service::<ricecoder_cli::AccessibilitySettings>().is_some());
    assert!(ricecoder_cli::di::get_service::<String>().is_none());
}

#[tokio::test]
async fn read_only_views_succeed_with_empty_registry() {
    for action in [
        ProvidersAction::List,
        ProvidersAction::Status { provider_id: None },
        ProvidersAction::Status {
            provider_id: Some("ghost".into()),
        },
        ProvidersAction::Performance { provider_id: None },
        ProvidersAction::Performance {
            provider_id: Some("ghost".into()),
        },
        ProvidersAction::Health { provider_id: None },
        ProvidersAction::Models {
            provider_id: None,
            filter: None,
        },
        ProvidersAction::Models {
            provider_id: Some("ghost".into()),
            filter: Some("gpt".into()),
        },
        ProvidersAction::Community { provider_id: None },
        ProvidersAction::Community {
            provider_id: Some("ghost".into()),
        },
        ProvidersAction::Failover {
            provider_id: "ghost".into(),
        },
    ] {
        let label = format!("{action:?}");
        let r = run(action).await;
        assert!(r.is_ok(), "{label}: {:?}", r.err().map(|e| e.to_string()));
    }
}

#[tokio::test]
async fn unknown_provider_is_reported_for_switch_and_health() {
    let e = err_text(
        run(ProvidersAction::Switch {
            provider_id: "ghost".into(),
        })
        .await,
    );
    assert!(e.contains("Failed to switch provider"), "{e}");
    assert!(e.contains("ghost"));

    let e = err_text(
        run(ProvidersAction::Health {
            provider_id: Some("ghost".into()),
        })
        .await,
    );
    assert!(e.contains("Health check failed"), "{e}");
    assert!(e.contains("ghost"));
}

fn configure(provider: &str, setting: &str, value: &str) -> ProvidersAction {
    ProvidersAction::Configure {
        provider_id: provider.into(),
        setting: setting.into(),
        value: value.into(),
    }
}

#[tokio::test]
async fn configure_validates_inputs() {
    assert!(
        err_text(run(configure(" ", "api_key", "v")).await).contains("Provider ID cannot be empty")
    );
    assert!(err_text(run(configure("openai", "  ", "v")).await)
        .contains("Setting name cannot be empty"));
    let long = "x".repeat(1001);
    assert!(err_text(run(configure("openai", "api_key", &long)).await).contains("too long"));
    assert!(err_text(run(configure("mystery", "api_key", "v")).await)
        .contains("Unknown provider 'mystery'"));
    assert!(
        err_text(run(configure("anthropic", "organization", "v")).await)
            .contains("Unknown setting 'organization' for Anthropic")
    );
    assert!(err_text(run(configure("openai", "bogus", "v")).await)
        .contains("Unknown setting 'bogus' for OpenAI"));
}

#[tokio::test]
async fn configure_accepts_known_settings() {
    for (p, s) in [
        ("anthropic", "api_key"),
        ("anthropic", "temperature"),
        ("openai", "organization"),
        ("openai", "max_tokens"),
    ] {
        run(configure(p, s, "test-value")).await.unwrap();
    }
    let exactly_max = "x".repeat(1000);
    run(configure("openai", "model", &exactly_max))
        .await
        .unwrap();
}
