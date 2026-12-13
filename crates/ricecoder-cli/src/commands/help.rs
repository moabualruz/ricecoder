// Help and tutorial command

use async_trait::async_trait;

use super::Command;
use crate::{error::CliResult, output::OutputStyle};

macro_rules! outln {
    ($o:expr) => {{
        $o.push('\n');
    }};
    ($o:expr, $($a:tt)*) => {{
        use std::fmt::Write as _;
        let _ = writeln!($o, $($a)*);
    }};
}

/// Help and tutorial command
pub struct HelpCommand {
    pub topic: Option<String>,
}

impl HelpCommand {
    pub fn new(topic: Option<String>) -> Self {
        Self { topic }
    }

    /// Render the help text for the configured topic
    pub fn render(&self) -> String {
        match &self.topic {
            None => self.render_main_help(),
            Some(topic) => match topic.as_str() {
                "tutorial" => self.render_tutorial(),
                "troubleshooting" => self.render_troubleshooting(),
                _ => self.render_command_help(topic),
            },
        }
    }

    fn render_main_help(&self) -> String {
        let mut out = String::new();
        let style = OutputStyle::default();
        outln!(
            out,
            "{}",
            style.section("RiceCoder - Spec-Driven Code Generation")
        );
        outln!(out);
        outln!(
            out,
            "RiceCoder is a terminal-first, spec-driven coding assistant that helps you"
        );
        outln!(
            out,
            "write better code through research-first project analysis and AI-powered generation."
        );
        outln!(out);

        outln!(out, "{}", style.section("Quick Start"));
        outln!(out);
        outln!(
            out,
            "{}",
            style.numbered_item(1, "Initialize a new project")
        );
        outln!(out, "   rice init");
        outln!(out);
        outln!(out, "{}", style.numbered_item(2, "Create a specification"));
        outln!(out, "   Create a file with your requirements and design");
        outln!(out);
        outln!(out, "{}", style.numbered_item(3, "Generate code"));
        outln!(out, "   rice gen --spec my-spec.md");
        outln!(out);

        outln!(out, "{}", style.section("Available Commands"));
        outln!(out);
        outln!(
            out,
            "{}",
            style.key_value("init", "Initialize a new ricecoder project")
        );
        outln!(
            out,
            "{}",
            style.key_value("gen", "Generate code from specifications")
        );
        outln!(out, "{}", style.key_value("chat", "Interactive chat mode"));
        outln!(out, "{}", style.key_value("config", "Manage configuration"));
        outln!(out, "{}", style.key_value("lsp", "Start LSP server"));
        outln!(out, "{}", style.key_value("help", "Show this help message"));
        outln!(out);

        outln!(out, "{}", style.section("Getting Help"));
        outln!(out);
        outln!(out, "For help on a specific command:");
        outln!(out, "   rice help <command>");
        outln!(out);
        outln!(out, "For tutorials:");
        outln!(out, "   rice help tutorial");
        outln!(out);
        outln!(out, "For common issues:");
        outln!(out, "   rice help troubleshooting");
        outln!(out);
        outln!(out, "For keyboard shortcuts:");
        outln!(out, "   rice help shortcuts");
        outln!(out);
        outln!(out, "For accessibility features:");
        outln!(out, "   rice help accessibility");
        outln!(out);

        outln!(out, "{}", style.section("Resources"));
        outln!(out);
        outln!(
            out,
            "{}",
            style.link(
                "Documentation",
                "https://github.com/moabualruz/ricecoder/wiki/docs"
            )
        );
        outln!(
            out,
            "{}",
            style.link(
                "Examples",
                "https://github.com/moabualruz/ricecoder/wiki/examples"
            )
        );
        outln!(
            out,
            "{}",
            style.link("GitHub", "https://github.com/ricecoder/ricecoder")
        );
        outln!(out);
        out
    }

    fn render_command_help(&self, command: &str) -> String {
        let mut out = String::new();
        use crate::accessibility::{AccessibilityFeatures, KeyboardShortcuts};

        let style = OutputStyle::default();
        match command {
            "shortcuts" => {
                KeyboardShortcuts::print_all();
                return out;
            }
            "accessibility" => {
                AccessibilityFeatures::print_guide();
                return out;
            }
            "init" => {
                outln!(out, "{}", style.section("rice init - Initialize a Project"));
                outln!(out);
                outln!(
                    out,
                    "Initialize a new RiceCoder project with interactive setup."
                );
                outln!(out);
                outln!(out, "{}", style.header("Usage"));
                outln!(out, "   rice init [PATH]");
                outln!(out);
                outln!(out, "{}", style.header("Arguments"));
                outln!(
                    out,
                    "{}",
                    style.key_value("PATH", "Project directory (default: current)")
                );
                outln!(out);
                outln!(out, "{}", style.header("What it does"));
                outln!(out, "{}", style.list_item("Creates .agent/ directory"));
                outln!(
                    out,
                    "{}",
                    style.list_item("Generates ricecoder.toml configuration")
                );
                outln!(out, "{}", style.list_item("Creates example specification"));
                outln!(out, "{}", style.list_item("Creates README.md"));
                outln!(out);
                outln!(out, "{}", style.header("Example"));
                outln!(out, "   rice init my-project");
                outln!(out);
            }
            "gen" => {
                outln!(out, "{}", style.section("rice gen - Generate Code"));
                outln!(out);
                outln!(out, "Generate code from specifications using AI.");
                outln!(out);
                outln!(out, "{}", style.header("Usage"));
                outln!(out, "   rice gen --spec <FILE>");
                outln!(out);
                outln!(out, "{}", style.header("Options"));
                outln!(
                    out,
                    "{}",
                    style.key_value("--spec FILE", "Specification file to use")
                );
                outln!(
                    out,
                    "{}",
                    style.key_value("--provider", "AI provider to use")
                );
                outln!(out, "{}", style.key_value("--output", "Output directory"));
                outln!(out);
                outln!(out, "{}", style.header("Example"));
                outln!(out, "   rice gen --spec my-spec.md");
                outln!(out);
            }
            "chat" => {
                outln!(out, "{}", style.section("rice chat - Interactive Chat"));
                outln!(out);
                outln!(out, "Start an interactive chat session with RiceCoder.");
                outln!(out);
                outln!(out, "{}", style.header("Usage"));
                outln!(out, "   rice chat [MESSAGE]");
                outln!(out);
                outln!(out, "{}", style.header("Arguments"));
                outln!(
                    out,
                    "{}",
                    style.key_value("MESSAGE", "Initial message (optional)")
                );
                outln!(out);
                outln!(out, "{}", style.header("Commands in chat"));
                outln!(out, "{}", style.key_value("/exit", "Exit chat mode"));
                outln!(out, "{}", style.key_value("/help", "Show chat help"));
                outln!(out, "{}", style.key_value("/clear", "Clear chat history"));
                outln!(out);
                outln!(out, "{}", style.header("Example"));
                outln!(out, "   rice chat");
                outln!(out, "   rice chat \"How do I create a REST API?\"");
                outln!(out);
            }
            "config" => {
                outln!(
                    out,
                    "{}",
                    style.section("rice config - Manage Configuration")
                );
                outln!(out);
                outln!(out, "View and manage RiceCoder configuration.");
                outln!(out);
                outln!(out, "{}", style.header("Usage"));
                outln!(out, "   rice config [ACTION]");
                outln!(out);
                outln!(out, "{}", style.header("Actions"));
                outln!(
                    out,
                    "{}",
                    style.key_value("show", "Show current configuration")
                );
                outln!(
                    out,
                    "{}",
                    style.key_value("set", "Set a configuration value")
                );
                outln!(
                    out,
                    "{}",
                    style.key_value("get", "Get a configuration value")
                );
                outln!(out);
                outln!(out, "{}", style.header("Example"));
                outln!(out, "   rice config show");
                outln!(out, "   rice config set providers.default anthropic");
                outln!(out);
            }
            _ => {
                outln!(
                    out,
                    "{}",
                    style.error(&format!("Unknown command: {}", command))
                );
                outln!(out);
                outln!(out, "Run 'rice help' for available commands.");
            }
        }
        out
    }

    fn render_tutorial(&self) -> String {
        let mut out = String::new();
        let style = OutputStyle::default();
        outln!(out, "{}", style.section("RiceCoder Tutorial"));
        outln!(out);

        outln!(out, "{}", style.header("1. Getting Started"));
        outln!(out);
        outln!(out, "First, initialize a new project:");
        outln!(out, "   rice init my-project");
        outln!(out);
        outln!(out, "This creates:");
        outln!(
            out,
            "{}",
            style.list_item(".agent/ricecoder.toml - Configuration")
        );
        outln!(
            out,
            "{}",
            style.list_item(".agent/example-spec.md - Example specification")
        );
        outln!(
            out,
            "{}",
            style.list_item("README.md - Project documentation")
        );
        outln!(out);

        outln!(out, "{}", style.header("2. Create a Specification"));
        outln!(out);
        outln!(out, "Create a file with your requirements and design:");
        outln!(out);
        outln!(out, "   # my-feature.md");
        outln!(out, "   ## Requirements");
        outln!(out, "   - User can create tasks");
        outln!(out, "   - Tasks are persisted to storage");
        outln!(out);
        outln!(out, "   ## Design");
        outln!(out, "   - Use SQLite for storage");
        outln!(out, "   - REST API for task management");
        outln!(out);

        outln!(out, "{}", style.header("3. Generate Code"));
        outln!(out);
        outln!(out, "Generate code from your specification:");
        outln!(out, "   rice gen --spec my-feature.md");
        outln!(out);
        outln!(out, "RiceCoder will:");
        outln!(out, "{}", style.list_item("Analyze your specification"));
        outln!(
            out,
            "{}",
            style.list_item("Generate code based on requirements")
        );
        outln!(out, "{}", style.list_item("Create tests"));
        outln!(out, "{}", style.list_item("Generate documentation"));
        outln!(out);

        outln!(out, "{}", style.header("4. Review and Refine"));
        outln!(out);
        outln!(out, "Review the generated code and refine as needed:");
        outln!(out, "   rice chat \"How can I improve this code?\"");
        outln!(out);

        outln!(out, "{}", style.header("5. Deploy"));
        outln!(out);
        outln!(out, "Once satisfied, deploy your code:");
        outln!(out, "   git add .");
        outln!(out, "   git commit -m \"Add generated feature\"");
        outln!(out, "   git push");
        outln!(out);

        outln!(out, "{}", style.section("Tips & Tricks"));
        outln!(out);
        outln!(
            out,
            "{}",
            style.tip("Use detailed specifications for better results")
        );
        outln!(
            out,
            "{}",
            style.tip("Include examples in your requirements")
        );
        outln!(out, "{}", style.tip("Review generated code before using"));
        outln!(
            out,
            "{}",
            style.tip("Use chat mode for interactive refinement")
        );
        outln!(out);

        outln!(out, "{}", style.section("Learn More"));
        outln!(out);
        outln!(
            out,
            "{}",
            style.link(
                "Full Documentation",
                "https://github.com/moabualruz/ricecoder/wiki/docs"
            )
        );
        outln!(
            out,
            "{}",
            style.link(
                "Examples",
                "https://github.com/moabualruz/ricecoder/wiki/examples"
            )
        );
        outln!(
            out,
            "{}",
            style.link(
                "Best Practices",
                "https://github.com/moabualruz/ricecoder/wiki"
            )
        );
        outln!(out);
        out
    }

    fn render_troubleshooting(&self) -> String {
        let mut out = String::new();
        let style = OutputStyle::default();
        outln!(out, "{}", style.section("Troubleshooting"));
        outln!(out);

        outln!(out, "{}", style.header("Common Issues"));
        outln!(out);

        outln!(
            out,
            "{}",
            style.header("Q: \"Provider error: Invalid API key\"")
        );
        outln!(out);
        outln!(out, "A: Check your API key configuration:");
        outln!(out, "   1. Run: rice config show");
        outln!(out, "   2. Verify your API key is set correctly");
        outln!(
            out,
            "   3. Check: https://github.com/moabualruz/ricecoder/wiki"
        );
        outln!(out);

        outln!(
            out,
            "{}",
            style.header("Q: \"Configuration error: File not found\"")
        );
        outln!(out);
        outln!(out, "A: Initialize your project first:");
        outln!(out, "   rice init");
        outln!(out);

        outln!(
            out,
            "{}",
            style.header("Q: \"Generation failed: Invalid specification\"")
        );
        outln!(out);
        outln!(out, "A: Check your specification format:");
        outln!(out, "   1. Review the example: .agent/example-spec.md");
        outln!(out, "   2. Ensure all required sections are present");
        outln!(
            out,
            "   3. Check: https://github.com/moabualruz/ricecoder/wiki"
        );
        outln!(out);

        outln!(
            out,
            "{}",
            style.header("Q: \"Network error: Connection refused\"")
        );
        outln!(out);
        outln!(out, "A: Check your network connection:");
        outln!(out, "   1. Verify internet connectivity");
        outln!(out, "   2. Check firewall settings");
        outln!(out, "   3. Try again later if provider is down");
        outln!(out);

        outln!(out, "{}", style.section("Getting Help"));
        outln!(out);
        outln!(out, "If you can't find the answer:");
        outln!(out);
        outln!(
            out,
            "{}",
            style.list_item(
                "Check the documentation: https://github.com/moabualruz/ricecoder/wiki/docs"
            )
        );
        outln!(
            out,
            "{}",
            style.list_item("Search GitHub issues: https://github.com/ricecoder/ricecoder/issues")
        );
        outln!(
            out,
            "{}",
            style.list_item(
                "Ask in discussions: https://github.com/ricecoder/ricecoder/discussions"
            )
        );
        outln!(out);
        out
    }
}
#[async_trait::async_trait]
impl Command for HelpCommand {
    async fn execute(&self) -> CliResult<()> {
        print!("{}", self.render());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(topic: Option<&str>) -> String {
        HelpCommand::new(topic.map(str::to_string)).render()
    }

    #[test]
    fn main_help_lists_sections_and_commands() {
        let text = render(None);
        for needle in [
            "RiceCoder - Spec-Driven Code Generation",
            "Quick Start",
            "Available Commands",
            "init: Initialize a new ricecoder project",
            "gen: Generate code from specifications",
            "Getting Help",
            "Resources",
        ] {
            assert!(text.contains(needle), "missing {needle:?}");
        }
    }

    #[test]
    fn command_help_is_specific_per_command() {
        assert!(render(Some("init")).contains("rice init - Initialize a Project"));
        assert!(render(Some("gen")).contains("rice gen - Generate Code"));
        assert!(render(Some("gen")).contains("--spec FILE: Specification file to use"));
        assert!(render(Some("chat")).contains("rice chat - Interactive Chat"));
        let config = render(Some("config"));
        assert!(config.contains("rice config set providers.default anthropic"));
        assert!(!config.contains("rice init - Initialize"));
    }

    #[test]
    fn unknown_topic_does_not_render_known_sections() {
        let text = render(Some("nonexistent-topic"));
        assert!(!text.contains("rice init - Initialize a Project"));
        assert!(!text.contains("RiceCoder Tutorial"));
    }

    #[test]
    fn tutorial_and_troubleshooting_topics() {
        assert!(render(Some("tutorial")).contains("RiceCoder Tutorial"));
        assert!(render(Some("tutorial")).contains("Tips & Tricks"));
        let t = render(Some("troubleshooting"));
        assert!(t.contains("Troubleshooting"));
        assert!(!t.contains("RiceCoder Tutorial"));
    }

    #[test]
    fn shortcuts_and_accessibility_topics_return_without_body() {
        assert!(render(Some("shortcuts")).is_empty());
        assert!(render(Some("accessibility")).is_empty());
    }

    #[tokio::test]
    async fn execute_succeeds_for_every_topic() {
        for topic in [
            None,
            Some("tutorial"),
            Some("troubleshooting"),
            Some("init"),
            Some("bogus"),
        ] {
            let cmd = HelpCommand::new(topic.map(str::to_string));
            assert!(cmd.execute().await.is_ok());
        }
    }
}
