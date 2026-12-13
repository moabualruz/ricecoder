use std::path::PathBuf;

use ricecoder_keybinds::error as kb;
use ricecoder_storage::{IoOperation, StorageError as ExtStorage};
use ricecoder_tui::error::*;

fn io() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, "gone")
}

#[test]
fn convenience_constructors_format_messages() {
    let cases: Vec<(TuiError, &str)> = vec![
        (TuiError::config("a"), "Configuration error: a"),
        (TuiError::theme("a"), "Theme error: a"),
        (TuiError::render("a"), "Rendering error: a"),
        (TuiError::widget("a"), "Widget error: a"),
        (TuiError::event("a"), "Event error: a"),
        (TuiError::command("a"), "Command error: a"),
        (TuiError::vcs("a"), "VCS error: a"),
        (TuiError::lsp("a"), "LSP error: a"),
        (TuiError::terminal("a"), "Terminal error: a"),
        (TuiError::image("a"), "Image error: a"),
        (TuiError::markdown("a"), "Markdown error: a"),
        (TuiError::toml("a"), "TOML error: a"),
        (TuiError::task("a"), "Task error: a"),
        (TuiError::performance("a"), "Performance error: a"),
        (TuiError::accessibility("a"), "Accessibility error: a"),
        (TuiError::security("a"), "Security error: a"),
        (TuiError::network("a"), "Network error: a"),
        (TuiError::validation("f", "m"), "Validation error: f - m"),
        (TuiError::state("a"), "State error: a"),
        (TuiError::init("a"), "Initialization error: a"),
        (TuiError::shutdown("a"), "Shutdown error: a"),
        (
            TuiError::timeout("op", 50),
            "Timeout error: op timed out after 50ms",
        ),
        (TuiError::cancelled("op"), "Operation cancelled: op"),
        (
            TuiError::resource_exhausted("mem"),
            "Resource exhausted: mem",
        ),
        (TuiError::version("v"), "Version error: v"),
        (TuiError::plugin("p"), "Plugin error: p"),
        (TuiError::internal("i"), "Internal error: i"),
    ];
    for (e, msg) in cases {
        assert_eq!(e.to_string(), msg);
    }
}

#[test]
fn from_conversions_wrap_sources() {
    let e: TuiError = io().into();
    assert_eq!(e.to_string(), "IO error: gone");
    assert!(matches!(e, TuiError::Io { .. }));

    let e: TuiError = SessionError::NotFound { id: "s".into() }.into();
    assert_eq!(e.to_string(), "Session error: Session not found: s");

    let e: TuiError = ProviderError::AuthError.into();
    assert_eq!(e.to_string(), "Provider error: Authentication failed");

    let e: TuiError = ToolError::NotFound { name: "t".into() }.into();
    assert_eq!(e.to_string(), "Tool error: Tool not found: t");

    let e: TuiError = ClipboardError::NotAvailable.into();
    assert_eq!(e.to_string(), "Clipboard error: Clipboard not available");

    let e: TuiError = StorageError::Internal("x".into()).into();
    assert_eq!(e.to_string(), "Storage error: Internal error: x");

    let e: TuiError = KeybindError::Parse {
        message: "p".into(),
    }
    .into();
    assert_eq!(e.to_string(), "Keybind error: Parse error: p");

    let e: TuiError = serde_json::from_str::<u8>("x").unwrap_err().into();
    assert!(e.to_string().starts_with("JSON error: "));

    let e: TuiError = serde_yaml::from_str::<Vec<u8>>("{a").unwrap_err().into();
    assert!(e.to_string().starts_with("YAML error: "));

    let pattern = std::env::args().next().map(|_| "(").unwrap();
    let e: TuiError = regex::Regex::new(pattern).unwrap_err().into();
    assert!(e.to_string().starts_with("Regex error: "));
}

#[test]
fn tui_result_alias_propagates_question_mark() {
    fn f() -> TuiResult<()> {
        Err(std::io::Error::other("x"))?;
        Ok(())
    }
    assert!(matches!(f(), Err(TuiError::Io { .. })));
}

#[test]
fn session_error_messages() {
    let cases: Vec<(SessionError, &str)> = vec![
        (
            SessionError::NotFound { id: "1".into() },
            "Session not found: 1",
        ),
        (
            SessionError::AlreadyExists { id: "1".into() },
            "Session already exists: 1",
        ),
        (
            SessionError::Corrupted {
                id: "1".into(),
                reason: "r".into(),
            },
            "Session corrupted: 1 - r",
        ),
        (
            SessionError::SaveFailed {
                id: "1".into(),
                source: io(),
            },
            "Failed to save session 1: gone",
        ),
        (
            SessionError::LoadFailed {
                id: "1".into(),
                source: io(),
            },
            "Failed to load session 1: gone",
        ),
        (
            SessionError::MigrationFailed {
                id: "1".into(),
                reason: "r".into(),
            },
            "Failed to migrate session 1: r",
        ),
        (
            SessionError::LimitExceeded { current: 3, max: 2 },
            "Session limit exceeded: 3/2",
        ),
        (SessionError::Locked { id: "1".into() }, "Session locked: 1"),
        (
            SessionError::Expired { id: "1".into() },
            "Session expired: 1",
        ),
        (
            SessionError::InvalidData {
                field: "f".into(),
                reason: "r".into(),
            },
            "Invalid session data: f - r",
        ),
    ];
    for (e, msg) in cases {
        assert_eq!(e.to_string(), msg);
    }
}

#[test]
fn tool_error_messages() {
    let n = || "t".to_string();
    let cases: Vec<(ToolError, &str)> = vec![
        (ToolError::NotFound { name: n() }, "Tool not found: t"),
        (
            ToolError::ExecutionFailed {
                name: n(),
                message: "m".into(),
            },
            "Tool execution failed: t - m",
        ),
        (
            ToolError::Timeout {
                name: n(),
                timeout: 9,
            },
            "Tool timeout: t after 9ms",
        ),
        (
            ToolError::PermissionDenied { name: n() },
            "Tool permission denied: t",
        ),
        (
            ToolError::ConfigError {
                name: n(),
                message: "m".into(),
            },
            "Tool configuration error: t - m",
        ),
        (
            ToolError::InputValidationFailed {
                name: n(),
                field: "f".into(),
                reason: "r".into(),
            },
            "Tool input validation failed: t - f: r",
        ),
        (
            ToolError::OutputParsingFailed {
                name: n(),
                reason: "r".into(),
            },
            "Tool output parsing failed: t - r",
        ),
        (
            ToolError::ResourceExhausted {
                name: n(),
                resource: "cpu".into(),
            },
            "Tool resource exhausted: t - cpu",
        ),
        (ToolError::Cancelled { name: n() }, "Tool cancelled: t"),
    ];
    for (e, msg) in cases {
        assert_eq!(e.to_string(), msg);
    }
}

#[test]
fn provider_error_messages() {
    let cases: Vec<(ProviderError, &str)> = vec![
        (ProviderError::NotFound("p".into()), "Provider not found: p"),
        (ProviderError::AuthError, "Authentication failed"),
        (
            ProviderError::RateLimited(30),
            "Rate limited, retry after 30 seconds",
        ),
        (
            ProviderError::ContextTooLarge(10, 5),
            "Context too large: 10 tokens, max 5",
        ),
        (ProviderError::NetworkError, "Network error"),
        (
            ProviderError::ProviderError("x".into()),
            "Provider error: x",
        ),
        (
            ProviderError::ConfigError("x".into()),
            "Configuration error: x",
        ),
        (ProviderError::InvalidModel("m".into()), "Invalid model: m"),
        (
            ProviderError::ModelNotAvailable("m".into()),
            "Model not available: m",
        ),
        (
            ProviderError::SerializationError("s".into()),
            "Serialization error: s",
        ),
        (ProviderError::Internal("i".into()), "Internal error: i"),
    ];
    for (e, msg) in cases {
        assert_eq!(e.to_string(), msg);
    }
}

#[test]
fn clipboard_error_messages() {
    assert_eq!(
        ClipboardError::OperationFailed {
            message: "m".into()
        }
        .to_string(),
        "Clipboard operation failed: m"
    );
    assert_eq!(
        ClipboardError::ContentTooLarge { size: 7 }.to_string(),
        "Content too large for clipboard: 7 bytes"
    );
    assert_eq!(
        ClipboardError::UnsupportedContentType {
            content_type: "x/y".into()
        }
        .to_string(),
        "Unsupported content type: x/y"
    );
    assert_eq!(
        ClipboardError::PermissionDenied.to_string(),
        "Clipboard permission denied"
    );
}

#[test]
fn storage_error_messages() {
    let p = || PathBuf::from("/a/b");
    assert_eq!(
        StorageError::IoError {
            path: p(),
            operation: "read".into(),
            source: io()
        }
        .to_string(),
        "IO error: read on /a/b: gone"
    );
    assert_eq!(
        StorageError::ParseError {
            path: p(),
            format: "json".into(),
            message: "m".into()
        }
        .to_string(),
        "Parse error: /a/b as json: m"
    );
    assert_eq!(
        StorageError::ValidationError {
            field: "f".into(),
            message: "m".into()
        }
        .to_string(),
        "Validation error: f - m"
    );
    assert_eq!(
        StorageError::PathResolutionError {
            message: "m".into()
        }
        .to_string(),
        "Path resolution error: m"
    );
    assert_eq!(
        StorageError::EnvVarError {
            var_name: "V".into(),
            message: "m".into()
        }
        .to_string(),
        "Environment variable error: V - m"
    );
}

#[test]
fn keybind_error_messages() {
    assert_eq!(
        KeybindError::Registry {
            message: "m".into()
        }
        .to_string(),
        "Registry error: m"
    );
    assert_eq!(
        KeybindError::Profile {
            message: "m".into()
        }
        .to_string(),
        "Profile error: m"
    );
    assert_eq!(
        KeybindError::Persistence {
            message: "m".into()
        }
        .to_string(),
        "Persistence error: m"
    );
    assert_eq!(
        KeybindError::Engine {
            message: "m".into()
        }
        .to_string(),
        "Engine error: m"
    );
}

#[test]
fn keybind_conversions_carry_source_text() {
    let e: KeybindError = kb::EngineError::InvalidKeyCombo.into();
    assert_eq!(e.to_string(), "Engine error: Invalid key combination");
    let e: KeybindError = kb::RegistryError::KeyNotFound.into();
    assert_eq!(e.to_string(), "Registry error: Key combination not found");
    let e: KeybindError = kb::ProfileError::NoActiveProfile.into();
    assert_eq!(e.to_string(), "Profile error: No active profile set");
    let e: KeybindError = kb::ParseError::MissingField("k".into()).into();
    assert_eq!(e.to_string(), "Parse error: Missing required field: k");
    let e: KeybindError = kb::PersistenceError::FileNotFound("f".into()).into();
    assert_eq!(e.to_string(), "Persistence error: File not found: f");
}

#[test]
fn storage_conversion_maps_each_variant() {
    let e: StorageError = ExtStorage::IoError {
        path: PathBuf::from("/x"),
        operation: IoOperation::Write,
        source: io(),
    }
    .into();
    match e {
        StorageError::IoError {
            path, operation, ..
        } => {
            assert_eq!(path, PathBuf::from("/x"));
            assert_eq!(operation, "write");
        }
        other => panic!("unexpected {other:?}"),
    }

    let e: StorageError = ExtStorage::ParseError {
        path: PathBuf::from("/x"),
        format: "yaml".into(),
        message: "m".into(),
    }
    .into();
    assert!(matches!(e, StorageError::ParseError { ref format, .. } if format == "yaml"));

    let e: StorageError = ExtStorage::ValidationError {
        field: "f".into(),
        message: "m".into(),
    }
    .into();
    assert!(matches!(e, StorageError::ValidationError { ref field, .. } if field == "f"));

    let e: StorageError = ExtStorage::PathResolutionError {
        message: "m".into(),
    }
    .into();
    assert!(matches!(e, StorageError::PathResolutionError { ref message } if message == "m"));

    let e: StorageError = ExtStorage::EnvVarError {
        var_name: "V".into(),
        message: "m".into(),
    }
    .into();
    assert!(matches!(e, StorageError::EnvVarError { ref var_name, .. } if var_name == "V"));

    let e: StorageError = ExtStorage::Internal("i".into()).into();
    assert!(matches!(e, StorageError::Internal(ref s) if s == "i"));

    let e: StorageError = ExtStorage::PathResolutionError {
        message: "m".into(),
    }
    .into();
    assert_eq!(e.to_string(), "Path resolution error: m");
}

#[test]
fn storage_conversion_falls_back_to_internal_for_other_variants() {
    let e: StorageError = ExtStorage::StorageUnavailable {
        path: PathBuf::from("/q"),
        message: "offline".into(),
    }
    .into();
    match e {
        StorageError::Internal(s) => {
            assert!(s.starts_with("Unhandled storage error: "));
            assert!(s.contains("offline"));
        }
        other => panic!("unexpected {other:?}"),
    }
}
