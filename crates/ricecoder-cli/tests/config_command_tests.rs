//! Config command and config-derived defaults, isolated through `RICECODER_HOME`.

use ricecoder_cli::{
    commands::{
        config::{ConfigAction, ConfigCommand},
        ChatCommand, Command,
    },
    CliError,
};
use serial_test::serial;
use tempfile::TempDir;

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

async fn run(action: ConfigAction) -> Result<(), CliError> {
    ConfigCommand::new(action).execute().await
}

#[tokio::test]
#[serial(home)]
async fn list_on_fresh_home_succeeds() {
    let _h = Home::new();
    run(ConfigAction::List).await.unwrap();
}

#[tokio::test]
#[serial(home)]
async fn chat_defaults_without_config() {
    let _h = Home::new();
    let chat = ChatCommand::new(None, None, None);
    assert_eq!(chat.get_provider().unwrap(), "zen");
    assert_eq!(chat.get_model().unwrap(), "zen/big-pickle");
}

#[tokio::test]
#[serial(home)]
async fn set_rejects_unknown_and_malformed_keys() {
    let _h = Home::new();
    let err = run(ConfigAction::Set("bogus".into(), "v".into()))
        .await
        .unwrap_err();
    assert!(matches!(&err, CliError::Config(m) if m.contains("Unknown configuration key: bogus")));
    let err = run(ConfigAction::Set("providers..api_key".into(), "v".into()))
        .await
        .unwrap_err();
    assert!(matches!(&err, CliError::Config(m) if m.contains("Invalid key format")));
}

#[tokio::test]
#[serial(home)]
async fn unparsable_numbers_clear_the_value() {
    let _h = Home::new();
    run(ConfigAction::Set(
        "defaults.max_tokens".into(),
        "100".into(),
    ))
    .await
    .unwrap();
    run(ConfigAction::Set(
        "defaults.max_tokens".into(),
        "lots".into(),
    ))
    .await
    .unwrap();
    run(ConfigAction::Set(
        "defaults.temperature".into(),
        "hot".into(),
    ))
    .await
    .unwrap();
}
