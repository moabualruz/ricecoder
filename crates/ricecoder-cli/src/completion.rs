// Shell completion generation
// Adapted from automation/src/cli/completion.rs

use std::io;

use clap::CommandFactory;
use clap_complete::{generate, Shell};

use crate::router::Cli;

/// Generate shell completions
pub fn generate_completions(shell: &str) -> Result<(), String> {
    let shell = match shell.to_lowercase().as_str() {
        "bash" => Shell::Bash,
        "zsh" => Shell::Zsh,
        "fish" => Shell::Fish,
        "powershell" | "pwsh" => Shell::PowerShell,
        "elvish" => Shell::Elvish,
        _ => return Err(format!("Unknown shell: {}", shell)),
    };

    let mut cmd = Cli::command();
    generate(shell, &mut cmd, "rice", &mut io::stdout());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_shells_are_accepted_case_insensitively() {
        for shell in ["bash", "ZSH", "fish", "powershell", "pwsh", "elvish"] {
            assert!(generate_completions(shell).is_ok(), "{shell}");
        }
    }

    #[test]
    fn unknown_shell_is_rejected_with_name() {
        assert_eq!(
            generate_completions("tcsh").unwrap_err(),
            "Unknown shell: tcsh"
        );
    }
}
