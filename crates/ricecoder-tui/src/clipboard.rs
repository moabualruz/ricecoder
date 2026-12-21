//! Clipboard operations for copying content
//!
//! This module provides comprehensive clipboard support including:
//! - System clipboard via arboard
//! - Terminal OSC 52 sequences for remote sessions
//! - TMUX compatibility for wrapped sessions
//! - Special content formatting for code, messages, and transcripts

use std::io::{self, Write};

use base64::Engine as _;
use thiserror::Error;

/// Clipboard error types
#[derive(Debug, Error)]
pub enum ClipboardError {
    /// Failed to access clipboard
    #[error("Failed to access clipboard: {0}")]
    AccessError(String),

    /// Failed to copy content
    #[error("Failed to copy content: {0}")]
    CopyError(String),

    /// Failed to read from clipboard
    #[error("Failed to read from clipboard: {0}")]
    ReadError(String),

    /// Content is too large
    #[error("Content is too large to copy: {0} bytes")]
    ContentTooLarge(usize),

    /// OSC 52 not supported in terminal
    #[error("OSC 52 sequences not supported in this terminal")]
    Osc52NotSupported,

    /// TMUX version too old
    #[error("TMUX version {0} does not support OSC 52 passthrough")]
    TmuxVersionTooOld(String),

    /// Terminal detection failed
    #[error("Failed to detect terminal capabilities: {0}")]
    TerminalDetectionError(String),

    /// Invalid base64 encoding
    #[error("Invalid base64 encoding for OSC 52: {0}")]
    InvalidBase64(String),
}

/// Maximum clipboard content size (100 MB)
const MAX_CLIPBOARD_SIZE: usize = 100 * 1024 * 1024;

/// System clipboard wrapper using arboard with OSC 52 fallback
pub struct Clipboard;

impl Clipboard {
    /// Set clipboard content, trying arboard first then OSC 52
    pub fn set(content: &str) -> Result<(), ClipboardError> {
        // Try arboard first
        match arboard::Clipboard::new() {
            Ok(mut clipboard) => clipboard
                .set_text(content)
                .map_err(|e| ClipboardError::CopyError(e.to_string())),
            Err(_) => {
                // Fall back to OSC 52
                Osc52Clipboard::copy_text(content)
            }
        }
    }

    /// Get clipboard content
    pub fn get() -> Result<String, ClipboardError> {
        arboard::Clipboard::new()
            .map_err(|e| ClipboardError::AccessError(e.to_string()))?
            .get_text()
            .map_err(|e| ClipboardError::ReadError(e.to_string()))
    }
}

/// OSC 52 clipboard operations for terminal environments
pub struct Osc52Clipboard;

impl Osc52Clipboard {
    /// Copy text using OSC 52 escape sequences
    pub fn copy_text(text: &str) -> Result<(), ClipboardError> {
        // Check size limit
        if text.len() > MAX_CLIPBOARD_SIZE {
            return Err(ClipboardError::ContentTooLarge(text.len()));
        }

        // Encode as base64
        let encoded = base64::engine::general_purpose::STANDARD.encode(text);

        // Create OSC 52 sequence: \e]52;c;<base64>\e\\
        let sequence = format!("\x1b]52;c;{}\x1b\\", encoded);

        // Write to stdout
        let mut stdout = io::stdout();
        stdout.write_all(sequence.as_bytes()).map_err(|e| {
            ClipboardError::CopyError(format!("Failed to write OSC 52 sequence: {}", e))
        })?;
        stdout
            .flush()
            .map_err(|e| ClipboardError::CopyError(format!("Failed to flush stdout: {}", e)))?;

        Ok(())
    }

    /// Check if OSC 52 is supported in current terminal
    pub fn is_supported() -> bool {
        // Check for common terminals that support OSC 52
        if let Ok(term) = std::env::var("TERM") {
            matches!(
                term.as_str(),
                "xterm"
                    | "xterm-256color"
                    | "screen"
                    | "screen-256color"
                    | "tmux"
                    | "tmux-256color"
                    | "rxvt"
                    | "rxvt-256color"
                    | "alacritty"
                    | "kitty"
                    | "wezterm"
                    | "foot"
                    | "ghostty"
            )
        } else {
            false
        }
    }
}

/// TMUX clipboard wrapper for OSC 52 operations
pub struct TmuxClipboard;

impl TmuxClipboard {
    /// Copy text using TMUX passthrough for OSC 52
    pub fn copy_text(text: &str) -> Result<(), ClipboardError> {
        // Check TMUX version for OSC 52 support (requires TMUX >= 3.2)
        if let Ok(version) = Self::get_tmux_version() {
            if !Self::supports_osc52(&version) {
                return Err(ClipboardError::TmuxVersionTooOld(version));
            }
        }

        // Wrap OSC 52 sequence for TMUX passthrough
        let encoded = base64::engine::general_purpose::STANDARD.encode(text);
        let osc52 = format!("\x1b]52;c;{}\x1b\\", encoded);

        // TMUX passthrough sequence: \ePtmux;\e<osc52>\e\\
        let tmux_sequence = format!("\x1bPtmux;{}\x1b\\", osc52);

        let mut stdout = io::stdout();
        stdout.write_all(tmux_sequence.as_bytes()).map_err(|e| {
            ClipboardError::CopyError(format!("Failed to write TMUX sequence: {}", e))
        })?;
        stdout
            .flush()
            .map_err(|e| ClipboardError::CopyError(format!("Failed to flush stdout: {}", e)))?;

        Ok(())
    }

    /// Check if running inside TMUX
    pub fn is_in_tmux() -> bool {
        std::env::var("TMUX").is_ok()
    }

    /// Get TMUX version
    fn get_tmux_version() -> Result<String, ClipboardError> {
        use std::process::Command;

        let output = Command::new("tmux").arg("-V").output().map_err(|e| {
            ClipboardError::TerminalDetectionError(format!("Failed to run tmux -V: {}", e))
        })?;

        let version_output = String::from_utf8(output.stdout).map_err(|e| {
            ClipboardError::TerminalDetectionError(format!("Invalid TMUX version output: {}", e))
        })?;

        // Parse version from "tmux X.Y.Z"
        let version = version_output.trim().strip_prefix("tmux ").ok_or_else(|| {
            ClipboardError::TerminalDetectionError("Unexpected TMUX version format".to_string())
        })?;

        Ok(version.to_string())
    }

    /// Check if TMUX version supports OSC 52
    fn supports_osc52(version: &str) -> bool {
        // TMUX 3.2+ supports OSC 52 passthrough
        let parts: Vec<&str> = version.split('.').collect();
        if parts.len() >= 2 {
            let minor_digits: String = parts[1]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let (Ok(major), Ok(minor)) = (parts[0].parse::<u32>(), minor_digits.parse::<u32>()) {
                return major > 3 || (major == 3 && minor >= 2);
            }
        }
        false
    }
}

/// Clipboard backend types
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardBackend {
    /// System clipboard (arboard)
    System,
    /// Terminal OSC 52 sequences
    Osc52,
    /// TMUX passthrough
    Tmux,
}

/// Clipboard manager for copy operations with multiple backends
pub struct ClipboardManager {
    backend: ClipboardBackend,
}

impl Default for ClipboardManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardManager {
    /// Create a new clipboard manager with auto-detected backend
    pub fn new() -> Self {
        let backend = Self::detect_backend();
        Self { backend }
    }

    /// Create clipboard manager with specific backend
    pub fn with_backend(backend: ClipboardBackend) -> Self {
        Self { backend }
    }

    /// Detect the best available clipboard backend
    pub fn detect_backend() -> ClipboardBackend {
        // Priority: System > TMUX > OSC 52
        if TmuxClipboard::is_in_tmux() {
            if let Ok(version) = TmuxClipboard::get_tmux_version() {
                if TmuxClipboard::supports_osc52(&version) {
                    return ClipboardBackend::Tmux;
                }
            }
        }

        if Osc52Clipboard::is_supported() {
            return ClipboardBackend::Osc52;
        }

        ClipboardBackend::System
    }

    /// Copy text to clipboard using the configured backend
    pub fn copy_text(&self, text: &str) -> Result<(), ClipboardError> {
        // Check size limit
        if text.len() > MAX_CLIPBOARD_SIZE {
            return Err(ClipboardError::ContentTooLarge(text.len()));
        }

        match self.backend {
            ClipboardBackend::System => Self::copy_text_system(text),
            ClipboardBackend::Osc52 => Osc52Clipboard::copy_text(text),
            ClipboardBackend::Tmux => TmuxClipboard::copy_text(text),
        }
    }

    /// Copy text using system clipboard (arboard)
    fn copy_text_system(text: &str) -> Result<(), ClipboardError> {
        match arboard::Clipboard::new() {
            Ok(mut clipboard) => {
                clipboard
                    .set_text(text)
                    .map_err(|e| ClipboardError::CopyError(e.to_string()))?;
                Ok(())
            }
            Err(e) => Err(ClipboardError::AccessError(e.to_string())),
        }
    }

    /// Legacy static method for backward compatibility
    pub fn copy_text_static(text: &str) -> Result<(), ClipboardError> {
        Self::new().copy_text(text)
    }

    /// Read text from clipboard
    pub fn read_text() -> Result<String, ClipboardError> {
        match arboard::Clipboard::new() {
            Ok(mut clipboard) => clipboard
                .get_text()
                .map_err(|e| ClipboardError::ReadError(e.to_string())),
            Err(e) => Err(ClipboardError::AccessError(e.to_string())),
        }
    }

    /// Copy command block content
    pub fn copy_command_block(
        &self,
        command: &str,
        output: &str,
        status: &str,
    ) -> Result<(), ClipboardError> {
        let content = format!(
            "Command: {}\nStatus: {}\nOutput:\n{}",
            command, status, output
        );
        self.copy_text(&content)
    }

    /// Copy command output only
    pub fn copy_command_output(&self, output: &str) -> Result<(), ClipboardError> {
        self.copy_text(output)
    }

    /// Copy command text only
    pub fn copy_command_text(&self, command: &str) -> Result<(), ClipboardError> {
        self.copy_text(command)
    }

    /// Copy code block with syntax highlighting hints
    pub fn copy_code_block(
        &self,
        code: &str,
        language: Option<&str>,
    ) -> Result<(), ClipboardError> {
        let formatted = if let Some(lang) = language {
            format!("```{}\n{}\n```", lang, code)
        } else {
            format!("```\n{}\n```", code)
        };
        self.copy_text(&formatted)
    }

    /// Copy chat message with role and content
    pub fn copy_chat_message(
        &self,
        role: &str,
        content: &str,
        timestamp: Option<&str>,
    ) -> Result<(), ClipboardError> {
        let formatted = if let Some(ts) = timestamp {
            format!("[{}] **{}**: {}", ts, role, content)
        } else {
            format!("**{}**: {}", role, content)
        };
        self.copy_text(&formatted)
    }

    /// Copy conversation transcript
    pub fn copy_conversation_transcript(
        &self,
        messages: &[(&str, &str)],
    ) -> Result<(), ClipboardError> {
        let mut transcript = String::new();
        for (role, content) in messages {
            transcript.push_str(&format!("**{}**: {}\n\n", role, content));
        }
        self.copy_text(transcript.trim_end())
    }

    /// Copy formatted data with custom formatting
    pub fn copy_formatted_data(
        &self,
        data: &str,
        format: CopyFormat,
    ) -> Result<(), ClipboardError> {
        let formatted = match format {
            CopyFormat::Plain => data.to_string(),
            CopyFormat::Markdown => format!("```\n{}\n```", data),
            CopyFormat::Json => {
                if let Ok(json_value) = serde_json::from_str::<serde_json::Value>(data) {
                    serde_json::to_string_pretty(&json_value).unwrap_or_else(|_| data.to_string())
                } else {
                    data.to_string()
                }
            }
            CopyFormat::Yaml => data.to_string(), // Assume already in YAML format
            CopyFormat::Csv => data.to_string(),  // Assume already in CSV format
        };
        self.copy_text(&formatted)
    }

    /// Get current backend
    pub fn backend(&self) -> ClipboardBackend {
        self.backend
    }

    /// Check if current backend supports the operation
    pub fn supports_operation(&self) -> bool {
        match self.backend {
            ClipboardBackend::System => {
                // System clipboard is always available (may fail at runtime)
                true
            }
            ClipboardBackend::Osc52 => Osc52Clipboard::is_supported(),
            ClipboardBackend::Tmux => {
                TmuxClipboard::is_in_tmux()
                    && TmuxClipboard::get_tmux_version()
                        .map(|v| TmuxClipboard::supports_osc52(&v))
                        .unwrap_or(false)
            }
        }
    }

    /// Legacy static methods for backward compatibility
    pub fn copy_command_block_static(
        command: &str,
        output: &str,
        status: &str,
    ) -> Result<(), ClipboardError> {
        Self::new().copy_command_block(command, output, status)
    }

    pub fn copy_command_output_static(output: &str) -> Result<(), ClipboardError> {
        Self::new().copy_command_output(output)
    }

    pub fn copy_command_text_static(command: &str) -> Result<(), ClipboardError> {
        Self::new().copy_command_text(command)
    }
}

/// Copy action feedback
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyFeedback {
    /// Copy was successful
    Success,
    /// Copy failed
    Failed,
    /// Copy was cancelled
    Cancelled,
}

impl CopyFeedback {
    /// Get display text for the feedback
    pub fn display_text(&self) -> &'static str {
        match self {
            CopyFeedback::Success => "✓ Copied to clipboard",
            CopyFeedback::Failed => "✗ Failed to copy",
            CopyFeedback::Cancelled => "⊘ Copy cancelled",
        }
    }
}

/// Content formatting options for clipboard operations
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyFormat {
    /// Plain text
    Plain,
    /// Markdown code block
    Markdown,
    /// Pretty-printed JSON
    Json,
    /// YAML format
    Yaml,
    /// CSV format
    Csv,
}

/// Copy operation state
#[derive(Debug, Clone)]
pub struct CopyOperation {
    /// Content being copied
    pub content: String,
    /// Copy feedback
    pub feedback: Option<CopyFeedback>,
    /// Feedback display duration in frames
    pub feedback_duration: u32,
    /// Current feedback frame counter
    pub feedback_frame: u32,
}

impl CopyOperation {
    /// Create a new copy operation
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            feedback: None,
            feedback_duration: 60, // ~1 second at 60 FPS
            feedback_frame: 0,
        }
    }

    /// Execute the copy operation
    pub fn execute(&mut self) -> Result<(), ClipboardError> {
        match ClipboardManager::copy_text_static(&self.content) {
            Ok(()) => {
                self.feedback = Some(CopyFeedback::Success);
                self.feedback_frame = 0;
                Ok(())
            }
            Err(e) => {
                self.feedback = Some(CopyFeedback::Failed);
                self.feedback_frame = 0;
                Err(e)
            }
        }
    }

    /// Update feedback animation
    pub fn update_feedback(&mut self) {
        if self.feedback.is_some() {
            self.feedback_frame += 1;
            if self.feedback_frame >= self.feedback_duration {
                self.feedback = None;
                self.feedback_frame = 0;
            }
        }
    }

    /// Check if feedback is visible
    pub fn is_feedback_visible(&self) -> bool {
        self.feedback.is_some()
    }

    /// Get current feedback
    pub fn get_feedback(&self) -> Option<CopyFeedback> {
        self.feedback
    }

    /// Get feedback progress (0.0 to 1.0)
    pub fn feedback_progress(&self) -> f32 {
        if self.feedback_duration == 0 {
            1.0
        } else {
            self.feedback_frame as f32 / self.feedback_duration as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn osc52() -> ClipboardManager {
        ClipboardManager::with_backend(ClipboardBackend::Osc52)
    }

    #[test]
    fn tmux_version_gate() {
        assert!(TmuxClipboard::supports_osc52("3.2"));
        assert!(TmuxClipboard::supports_osc52("3.4"));
        assert!(TmuxClipboard::supports_osc52("3.3a"));
        assert!(TmuxClipboard::supports_osc52("3.2a"));
        assert!(!TmuxClipboard::supports_osc52("3.1a"));
        assert!(TmuxClipboard::supports_osc52("4.0"));
        assert!(TmuxClipboard::supports_osc52("10.1.2"));
        assert!(!TmuxClipboard::supports_osc52("3.1"));
        assert!(!TmuxClipboard::supports_osc52("2.9"));
        assert!(!TmuxClipboard::supports_osc52("3"));
        assert!(!TmuxClipboard::supports_osc52("next-3.4"));
        assert!(!TmuxClipboard::supports_osc52(""));
    }

    #[test]
    fn error_messages_are_descriptive() {
        assert_eq!(
            ClipboardError::ContentTooLarge(7).to_string(),
            "Content is too large to copy: 7 bytes"
        );
        assert_eq!(
            ClipboardError::TmuxVersionTooOld("2.9".into()).to_string(),
            "TMUX version 2.9 does not support OSC 52 passthrough"
        );
        assert_eq!(
            ClipboardError::AccessError("x".into()).to_string(),
            "Failed to access clipboard: x"
        );
        assert_eq!(
            ClipboardError::CopyError("y".into()).to_string(),
            "Failed to copy content: y"
        );
        assert_eq!(
            ClipboardError::ReadError("z".into()).to_string(),
            "Failed to read from clipboard: z"
        );
        assert_eq!(
            ClipboardError::Osc52NotSupported.to_string(),
            "OSC 52 sequences not supported in this terminal"
        );
        assert_eq!(
            ClipboardError::TerminalDetectionError("d".into()).to_string(),
            "Failed to detect terminal capabilities: d"
        );
        assert_eq!(
            ClipboardError::InvalidBase64("b".into()).to_string(),
            "Invalid base64 encoding for OSC 52: b"
        );
    }

    #[test]
    fn with_backend_keeps_choice() {
        for b in [
            ClipboardBackend::System,
            ClipboardBackend::Osc52,
            ClipboardBackend::Tmux,
        ] {
            assert_eq!(ClipboardManager::with_backend(b).backend(), b);
        }
    }

    #[test]
    fn detect_backend_agrees_with_environment_probes() {
        let detected = ClipboardManager::detect_backend();
        assert_eq!(ClipboardManager::new().backend(), detected);
        if detected == ClipboardBackend::Tmux {
            assert!(TmuxClipboard::is_in_tmux());
        }
        if !TmuxClipboard::is_in_tmux() {
            let expected = if Osc52Clipboard::is_supported() {
                ClipboardBackend::Osc52
            } else {
                ClipboardBackend::System
            };
            assert_eq!(detected, expected);
        }
    }

    #[test]
    fn supports_operation_by_backend() {
        assert!(ClipboardManager::with_backend(ClipboardBackend::System).supports_operation());
        assert_eq!(osc52().supports_operation(), Osc52Clipboard::is_supported());
        let tmux = ClipboardManager::with_backend(ClipboardBackend::Tmux);
        if !TmuxClipboard::is_in_tmux() {
            assert!(!tmux.supports_operation());
        }
    }

    #[test]
    fn oversized_content_is_rejected_by_every_entry_point() {
        let big = "a".repeat(MAX_CLIPBOARD_SIZE + 1);
        for backend in [
            ClipboardBackend::System,
            ClipboardBackend::Osc52,
            ClipboardBackend::Tmux,
        ] {
            match ClipboardManager::with_backend(backend).copy_text(&big) {
                Err(ClipboardError::ContentTooLarge(n)) => assert_eq!(n, big.len()),
                other => panic!("{backend:?}: {other:?}"),
            }
        }
        assert!(matches!(
            Osc52Clipboard::copy_text(&big),
            Err(ClipboardError::ContentTooLarge(_))
        ));
        assert!(matches!(
            osc52().copy_command_text(&big),
            Err(ClipboardError::ContentTooLarge(_))
        ));
    }

    #[test]
    fn osc52_backend_copy_helpers_succeed() {
        let m = osc52();
        assert!(m.copy_text("hello").is_ok());
        assert!(Osc52Clipboard::copy_text("").is_ok());
        assert!(m.copy_command_block("ls", "out", "0").is_ok());
        assert!(m.copy_command_output("out").is_ok());
        assert!(m.copy_command_text("ls").is_ok());
        assert!(m.copy_code_block("fn x() {}", Some("rust")).is_ok());
        assert!(m.copy_code_block("x", None).is_ok());
        assert!(m.copy_chat_message("user", "hi", Some("10:00")).is_ok());
        assert!(m.copy_chat_message("user", "hi", None).is_ok());
        assert!(m
            .copy_conversation_transcript(&[("a", "1"), ("b", "2")])
            .is_ok());
        for f in [
            CopyFormat::Plain,
            CopyFormat::Markdown,
            CopyFormat::Json,
            CopyFormat::Yaml,
            CopyFormat::Csv,
        ] {
            assert!(m.copy_formatted_data("{\"a\":1}", f).is_ok(), "{f:?}");
            assert!(m.copy_formatted_data("not json", f).is_ok(), "{f:?}");
        }
    }

    #[test]
    fn copy_feedback_text() {
        assert_eq!(
            CopyFeedback::Success.display_text(),
            "✓ Copied to clipboard"
        );
        assert_eq!(CopyFeedback::Failed.display_text(), "✗ Failed to copy");
        assert_eq!(CopyFeedback::Cancelled.display_text(), "⊘ Copy cancelled");
    }

    #[test]
    fn copy_operation_feedback_animation() {
        let mut op = CopyOperation::new("text");
        assert_eq!(op.content, "text");
        assert!(!op.is_feedback_visible());
        assert_eq!(op.get_feedback(), None);
        op.update_feedback();
        assert_eq!(op.feedback_frame, 0);

        op.feedback = Some(CopyFeedback::Success);
        assert!(op.is_feedback_visible());
        assert_eq!(op.get_feedback(), Some(CopyFeedback::Success));
        op.feedback_duration = 4;
        op.update_feedback();
        op.update_feedback();
        assert!((op.feedback_progress() - 0.5).abs() < f32::EPSILON);
        op.update_feedback();
        op.update_feedback();
        assert_eq!(op.get_feedback(), None);
        assert_eq!(op.feedback_frame, 0);
    }

    #[test]
    fn feedback_progress_with_zero_duration_is_complete() {
        let mut op = CopyOperation::new(String::from("x"));
        op.feedback_duration = 0;
        assert_eq!(op.feedback_progress(), 1.0);
    }

    #[test]
    fn execute_sets_feedback_matching_result() {
        let mut op = CopyOperation::new("payload");
        let result = op.execute();
        match result {
            Ok(()) => assert_eq!(op.get_feedback(), Some(CopyFeedback::Success)),
            Err(_) => assert_eq!(op.get_feedback(), Some(CopyFeedback::Failed)),
        }
        assert_eq!(op.feedback_frame, 0);
    }
}
