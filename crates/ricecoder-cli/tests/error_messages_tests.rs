//! Complete short-message and suggestion coverage for every `CliError` variant.

use ricecoder_cli::CliError;

fn all_variants() -> Vec<CliError> {
    vec![
        CliError::CommandNotFound {
            command: "x".into(),
            suggestion: "init".into(),
        },
        CliError::InvalidArgument {
            message: "m".into(),
        },
        CliError::Io(std::io::Error::new(std::io::ErrorKind::Other, "disk")),
        CliError::Config("c".into()),
        CliError::Provider("p".into()),
        CliError::Generation("g".into()),
        CliError::Storage("s".into()),
        CliError::Internal("i".into()),
        CliError::FileNotFound { path: "/f".into() },
        CliError::PermissionDenied { path: "/p".into() },
        CliError::InvalidConfigFormat {
            details: "d".into(),
        },
        CliError::MissingField {
            field: "name".into(),
        },
        CliError::NetworkError {
            details: "n".into(),
        },
        CliError::Timeout {
            operation: "op".into(),
        },
        CliError::Validation {
            message: "v".into(),
        },
    ]
}

#[test]
fn short_messages_name_the_problem() {
    let expected = [
        "Command 'x' not found",
        "Invalid argument: m",
        "File operation failed: disk",
        "Configuration error: c",
        "Provider error: p",
        "Generation failed: g",
        "Storage error: s",
        "Internal error: i",
        "File not found: /f",
        "Permission denied: /p",
        "Invalid config format: d",
        "Missing field: name",
        "Network error: n",
        "Timeout: op",
        "Validation error: v",
    ];
    for (e, want) in all_variants().iter().zip(expected) {
        assert_eq!(e.short_message(), want);
    }
}

#[test]
fn display_messages_match_thiserror_templates() {
    let expected = [
        "Command not found: x. Did you mean: init?",
        "Invalid argument: m",
        "IO error: disk",
        "Configuration error: c",
        "Provider error: p",
        "Generation error: g",
        "Storage error: s",
        "Internal error: i",
        "File not found: /f",
        "Permission denied: /p",
        "Invalid configuration format: d",
        "Missing required field: name",
        "Network error: n",
        "Timeout: op",
        "Validation error: v",
    ];
    for (e, want) in all_variants().iter().zip(expected) {
        assert_eq!(e.to_string(), want);
    }
}

#[test]
fn every_variant_has_user_message_and_suggestions() {
    for e in all_variants() {
        assert!(!e.user_message().is_empty(), "{e:?}");
        assert!(!e.suggestions().is_empty(), "{e:?}");
        assert!(e.technical_details().contains(&format!("{:?}", e)));
    }
}

#[test]
fn specific_suggestions() {
    let net = CliError::NetworkError {
        details: "n".into(),
    }
    .suggestions();
    assert!(net.contains(&"Check firewall settings".to_string()));
    let perm = CliError::PermissionDenied { path: "p".into() }.suggestions();
    assert!(perm.contains(&"Check file permissions".to_string()));
    let timeout = CliError::Timeout {
        operation: "o".into(),
    }
    .suggestions();
    assert_eq!(timeout[0], "Try again");
    let invalid = CliError::InvalidArgument {
        message: "m".into(),
    }
    .suggestions();
    assert!(invalid[1].contains("rice help <command>"));
    let validation = CliError::Validation {
        message: "m".into(),
    }
    .suggestions();
    assert_eq!(validation.len(), 3);
    assert_eq!(
        CliError::Internal("i".into()).suggestions(),
        vec!["Check documentation for more details"]
    );
}
