//! Configured rules provider implementation
//!
//! This module implements the IdeProvider trait for custom IDE rules loaded
//! from YAML/JSON configuration files.

use std::path::PathBuf;

use async_trait::async_trait;
use ricecoder_storage::PathResolver;
use tracing::debug;

use crate::{
    error::{IdeError, IdeResult},
    provider::IdeProvider,
    types::*,
};

/// Rule for IDE completion
#[derive(Debug, Clone)]
pub struct CompletionRule {
    /// Pattern to match
    pub pattern: String,
    /// Completion items to suggest
    pub suggestions: Vec<CompletionItem>,
}

/// Rule for IDE diagnostics
#[derive(Debug, Clone)]
pub struct DiagnosticsRule {
    /// Pattern to match
    pub pattern: String,
    /// Diagnostics to report
    pub diagnostics: Vec<Diagnostic>,
}

/// Rule for IDE hover
#[derive(Debug, Clone)]
pub struct HoverRule {
    /// Pattern to match
    pub pattern: String,
    /// Hover information
    pub hover: Hover,
}

/// Rule for IDE definition
#[derive(Debug, Clone)]
pub struct DefinitionRule {
    /// Pattern to match
    pub pattern: String,
    /// Definition location
    pub location: Location,
}

/// Configured rules provider
pub struct ConfiguredRulesProvider {
    /// Language this provider supports
    language: String,
    /// Completion rules
    completion_rules: Vec<CompletionRule>,
    /// Diagnostics rules
    diagnostics_rules: Vec<DiagnosticsRule>,
    /// Hover rules
    hover_rules: Vec<HoverRule>,
    /// Definition rules
    definition_rules: Vec<DefinitionRule>,
}

impl ConfiguredRulesProvider {
    /// Create a new configured rules provider
    pub fn new(language: String) -> Self {
        ConfiguredRulesProvider {
            language,
            completion_rules: Vec::new(),
            diagnostics_rules: Vec::new(),
            hover_rules: Vec::new(),
            definition_rules: Vec::new(),
        }
    }

    /// Add a completion rule
    pub fn add_completion_rule(&mut self, rule: CompletionRule) {
        self.completion_rules.push(rule);
    }

    /// Add a diagnostics rule
    pub fn add_diagnostics_rule(&mut self, rule: DiagnosticsRule) {
        self.diagnostics_rules.push(rule);
    }

    /// Add a hover rule
    pub fn add_hover_rule(&mut self, rule: HoverRule) {
        self.hover_rules.push(rule);
    }

    /// Add a definition rule
    pub fn add_definition_rule(&mut self, rule: DefinitionRule) {
        self.definition_rules.push(rule);
    }

    /// Load rules from YAML configuration
    pub async fn load_from_yaml(language: String, yaml_content: &str) -> IdeResult<Self> {
        debug!(
            "Loading configured rules from YAML for language: {}",
            language
        );

        let mut provider = ConfiguredRulesProvider::new(language);

        // Parse YAML
        let config: serde_yaml::Value = serde_yaml::from_str(yaml_content)
            .map_err(|e| IdeError::config_error(format!("Failed to parse YAML rules: {}", e)))?;

        // Load completion rules
        if let Some(completions) = config.get("completions").and_then(|v| v.as_sequence()) {
            for completion in completions {
                if let Ok(rule) = Self::parse_completion_rule(completion) {
                    provider.add_completion_rule(rule);
                }
            }
        }

        // Load diagnostics rules
        if let Some(diagnostics) = config.get("diagnostics").and_then(|v| v.as_sequence()) {
            for diagnostic in diagnostics {
                if let Ok(rule) = Self::parse_diagnostics_rule(diagnostic) {
                    provider.add_diagnostics_rule(rule);
                }
            }
        }

        // Load hover rules
        if let Some(hovers) = config.get("hovers").and_then(|v| v.as_sequence()) {
            for hover in hovers {
                if let Ok(rule) = Self::parse_hover_rule(hover) {
                    provider.add_hover_rule(rule);
                }
            }
        }

        // Load definition rules
        if let Some(definitions) = config.get("definitions").and_then(|v| v.as_sequence()) {
            for definition in definitions {
                if let Ok(rule) = Self::parse_definition_rule(definition) {
                    provider.add_definition_rule(rule);
                }
            }
        }

        Ok(provider)
    }

    /// Load rules from JSON configuration
    pub async fn load_from_json(language: String, json_content: &str) -> IdeResult<Self> {
        debug!(
            "Loading configured rules from JSON for language: {}",
            language
        );

        let mut provider = ConfiguredRulesProvider::new(language);

        // Parse JSON
        let config: serde_json::Value = serde_json::from_str(json_content)
            .map_err(|e| IdeError::config_error(format!("Failed to parse JSON rules: {}", e)))?;

        // Convert to YAML value for uniform processing
        let yaml_config: serde_yaml::Value =
            serde_yaml::from_str(&serde_json::to_string(&config).unwrap()).map_err(|e| {
                IdeError::config_error(format!("Failed to convert JSON to YAML: {}", e))
            })?;

        // Load completion rules
        if let Some(completions) = yaml_config.get("completions").and_then(|v| v.as_sequence()) {
            for completion in completions {
                if let Ok(rule) = Self::parse_completion_rule(completion) {
                    provider.add_completion_rule(rule);
                }
            }
        }

        // Load diagnostics rules
        if let Some(diagnostics) = yaml_config.get("diagnostics").and_then(|v| v.as_sequence()) {
            for diagnostic in diagnostics {
                if let Ok(rule) = Self::parse_diagnostics_rule(diagnostic) {
                    provider.add_diagnostics_rule(rule);
                }
            }
        }

        // Load hover rules
        if let Some(hovers) = yaml_config.get("hovers").and_then(|v| v.as_sequence()) {
            for hover in hovers {
                if let Ok(rule) = Self::parse_hover_rule(hover) {
                    provider.add_hover_rule(rule);
                }
            }
        }

        // Load definition rules
        if let Some(definitions) = yaml_config.get("definitions").and_then(|v| v.as_sequence()) {
            for definition in definitions {
                if let Ok(rule) = Self::parse_definition_rule(definition) {
                    provider.add_definition_rule(rule);
                }
            }
        }

        Ok(provider)
    }

    /// Parse a completion rule from YAML/JSON
    fn parse_completion_rule(value: &serde_yaml::Value) -> IdeResult<CompletionRule> {
        let pattern = value
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| IdeError::config_error("Completion rule missing 'pattern' field"))?
            .to_string();

        let suggestions = value
            .get("suggestions")
            .and_then(|v| v.as_sequence())
            .map(|seq| {
                seq.iter()
                    .filter_map(|item| {
                        let label = item.get("label")?.as_str()?.to_string();
                        let kind = item
                            .get("kind")
                            .and_then(|k| k.as_str())
                            .and_then(Self::parse_completion_kind)
                            .unwrap_or(CompletionItemKind::Text);
                        let detail = item
                            .get("detail")
                            .and_then(|d| d.as_str())
                            .map(|s| s.to_string());
                        let documentation = item
                            .get("documentation")
                            .and_then(|d| d.as_str())
                            .map(|s| s.to_string());
                        let insert_text = item
                            .get("insertText")
                            .and_then(|t| t.as_str())
                            .unwrap_or(&label)
                            .to_string();

                        Some(CompletionItem {
                            label,
                            kind,
                            detail,
                            documentation,
                            insert_text,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(CompletionRule {
            pattern,
            suggestions,
        })
    }

    /// Parse a diagnostics rule from YAML/JSON
    fn parse_diagnostics_rule(value: &serde_yaml::Value) -> IdeResult<DiagnosticsRule> {
        let pattern = value
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| IdeError::config_error("Diagnostics rule missing 'pattern' field"))?
            .to_string();

        let diagnostics = value
            .get("diagnostics")
            .and_then(|v| v.as_sequence())
            .map(|seq| {
                seq.iter()
                    .filter_map(|item| {
                        let message = item.get("message")?.as_str()?.to_string();
                        let severity = item
                            .get("severity")
                            .and_then(|s| s.as_str())
                            .and_then(Self::parse_severity)
                            .unwrap_or(DiagnosticSeverity::Information);
                        let source = item
                            .get("source")
                            .and_then(|s| s.as_str())
                            .unwrap_or("configured-rules")
                            .to_string();
                        let range = Range {
                            start: Position {
                                line: 0,
                                character: 0,
                            },
                            end: Position {
                                line: 0,
                                character: 0,
                            },
                        };

                        Some(Diagnostic {
                            range,
                            severity,
                            message,
                            source,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(DiagnosticsRule {
            pattern,
            diagnostics,
        })
    }

    /// Parse a hover rule from YAML/JSON
    fn parse_hover_rule(value: &serde_yaml::Value) -> IdeResult<HoverRule> {
        let pattern = value
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| IdeError::config_error("Hover rule missing 'pattern' field"))?
            .to_string();

        let contents = value
            .get("contents")
            .and_then(|v| v.as_str())
            .ok_or_else(|| IdeError::config_error("Hover rule missing 'contents' field"))?
            .to_string();

        let hover = Hover {
            contents,
            range: None,
        };

        Ok(HoverRule { pattern, hover })
    }

    /// Parse a definition rule from YAML/JSON
    fn parse_definition_rule(value: &serde_yaml::Value) -> IdeResult<DefinitionRule> {
        let pattern = value
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| IdeError::config_error("Definition rule missing 'pattern' field"))?
            .to_string();

        let file_path = value
            .get("file")
            .and_then(|v| v.as_str())
            .ok_or_else(|| IdeError::config_error("Definition rule missing 'file' field"))?
            .to_string();

        let line = value.get("line").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

        let character = value.get("character").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

        let location = Location {
            file_path,
            range: Range {
                start: Position { line, character },
                end: Position { line, character },
            },
        };

        Ok(DefinitionRule { pattern, location })
    }

    /// Parse completion kind from string
    fn parse_completion_kind(kind_str: &str) -> Option<CompletionItemKind> {
        match kind_str.to_lowercase().as_str() {
            "text" => Some(CompletionItemKind::Text),
            "method" => Some(CompletionItemKind::Method),
            "function" => Some(CompletionItemKind::Function),
            "constructor" => Some(CompletionItemKind::Constructor),
            "field" => Some(CompletionItemKind::Field),
            "variable" => Some(CompletionItemKind::Variable),
            "class" => Some(CompletionItemKind::Class),
            "interface" => Some(CompletionItemKind::Interface),
            "module" => Some(CompletionItemKind::Module),
            "property" => Some(CompletionItemKind::Property),
            "unit" => Some(CompletionItemKind::Unit),
            "value" => Some(CompletionItemKind::Value),
            "enum" => Some(CompletionItemKind::Enum),
            "keyword" => Some(CompletionItemKind::Keyword),
            "snippet" => Some(CompletionItemKind::Snippet),
            "color" => Some(CompletionItemKind::Color),
            "file" => Some(CompletionItemKind::File),
            "reference" => Some(CompletionItemKind::Reference),
            "folder" => Some(CompletionItemKind::Folder),
            "enummember" => Some(CompletionItemKind::EnumMember),
            "constant" => Some(CompletionItemKind::Constant),
            "struct" => Some(CompletionItemKind::Struct),
            "event" => Some(CompletionItemKind::Event),
            "operator" => Some(CompletionItemKind::Operator),
            "typeparameter" => Some(CompletionItemKind::TypeParameter),
            _ => None,
        }
    }

    /// Parse severity from string
    fn parse_severity(severity_str: &str) -> Option<DiagnosticSeverity> {
        match severity_str.to_lowercase().as_str() {
            "error" => Some(DiagnosticSeverity::Error),
            "warning" => Some(DiagnosticSeverity::Warning),
            "information" | "info" => Some(DiagnosticSeverity::Information),
            "hint" => Some(DiagnosticSeverity::Hint),
            _ => None,
        }
    }

    /// Check if context matches pattern (simple substring matching)
    fn matches_pattern(&self, pattern: &str, context: &str) -> bool {
        context.contains(pattern)
    }

    /// Read the source line at the cursor, or None when the file or line is unavailable
    async fn read_line(file_path: &str, position: Position) -> Option<String> {
        let path = PathResolver::expand_home(&PathBuf::from(file_path)).ok()?;
        let content = tokio::fs::read_to_string(&path).await.ok()?;
        content
            .lines()
            .nth(position.line as usize)
            .map(str::to_string)
    }

    /// Check if an occurrence of the pattern in the line covers the cursor column
    fn pattern_at_cursor(pattern: &str, line: &str, position: Position) -> bool {
        if pattern.is_empty() {
            return false;
        }
        let cursor = position.character as usize;
        line.match_indices(pattern).any(|(byte_start, _)| {
            let start = line[..byte_start].chars().count();
            let end = start + pattern.chars().count();
            (start..=end).contains(&cursor)
        })
    }
}

#[async_trait]
impl IdeProvider for ConfiguredRulesProvider {
    async fn get_completions(&self, params: &CompletionParams) -> IdeResult<Vec<CompletionItem>> {
        debug!(
            "Getting completions from configured rules for language: {}",
            self.language
        );

        let mut completions = Vec::new();

        for rule in &self.completion_rules {
            if self.matches_pattern(&rule.pattern, &params.context) {
                completions.extend(rule.suggestions.clone());
            }
        }

        Ok(completions)
    }

    async fn get_diagnostics(&self, params: &DiagnosticsParams) -> IdeResult<Vec<Diagnostic>> {
        debug!(
            "Getting diagnostics from configured rules for language: {}",
            self.language
        );

        let mut diagnostics = Vec::new();

        for rule in &self.diagnostics_rules {
            if self.matches_pattern(&rule.pattern, &params.source) {
                diagnostics.extend(rule.diagnostics.clone());
            }
        }

        Ok(diagnostics)
    }

    async fn get_hover(&self, params: &HoverParams) -> IdeResult<Option<Hover>> {
        debug!(
            "Getting hover from configured rules for language: {}",
            self.language
        );

        let Some(line) = Self::read_line(&params.file_path, params.position).await else {
            return Ok(None);
        };

        Ok(self
            .hover_rules
            .iter()
            .find(|rule| Self::pattern_at_cursor(&rule.pattern, &line, params.position))
            .map(|rule| rule.hover.clone()))
    }

    async fn get_definition(&self, params: &DefinitionParams) -> IdeResult<Option<Location>> {
        debug!(
            "Getting definition from configured rules for language: {}",
            self.language
        );

        let Some(line) = Self::read_line(&params.file_path, params.position).await else {
            return Ok(None);
        };

        Ok(self
            .definition_rules
            .iter()
            .find(|rule| Self::pattern_at_cursor(&rule.pattern, &line, params.position))
            .map(|rule| rule.location.clone()))
    }

    fn is_available(&self, language: &str) -> bool {
        language == self.language
    }

    fn name(&self) -> &str {
        "configured-rules"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_completion_kind() {
        assert_eq!(
            ConfiguredRulesProvider::parse_completion_kind("function"),
            Some(CompletionItemKind::Function)
        );
        assert_eq!(
            ConfiguredRulesProvider::parse_completion_kind("class"),
            Some(CompletionItemKind::Class)
        );
        assert_eq!(
            ConfiguredRulesProvider::parse_completion_kind("unknown"),
            None
        );
    }

    #[test]
    fn test_parse_severity() {
        assert_eq!(
            ConfiguredRulesProvider::parse_severity("error"),
            Some(DiagnosticSeverity::Error)
        );
        assert_eq!(
            ConfiguredRulesProvider::parse_severity("warning"),
            Some(DiagnosticSeverity::Warning)
        );
        assert_eq!(ConfiguredRulesProvider::parse_severity("unknown"), None);
    }

    #[test]
    fn test_new_provider() {
        let provider = ConfiguredRulesProvider::new("rust".to_string());
        assert_eq!(provider.language, "rust");
        assert!(provider.completion_rules.is_empty());
    }

    #[test]
    fn test_add_completion_rule() {
        let mut provider = ConfiguredRulesProvider::new("rust".to_string());
        let rule = CompletionRule {
            pattern: "fn ".to_string(),
            suggestions: vec![CompletionItem {
                label: "test".to_string(),
                kind: CompletionItemKind::Function,
                detail: None,
                documentation: None,
                insert_text: "test()".to_string(),
            }],
        };

        provider.add_completion_rule(rule);
        assert_eq!(provider.completion_rules.len(), 1);
    }

    #[test]
    fn test_matches_pattern() {
        let provider = ConfiguredRulesProvider::new("rust".to_string());
        assert!(provider.matches_pattern("fn ", "fn test() {"));
        assert!(!provider.matches_pattern("fn ", "let x = 5;"));
    }

    #[tokio::test]
    async fn test_get_completions_with_matching_rule() {
        let mut provider = ConfiguredRulesProvider::new("rust".to_string());
        let rule = CompletionRule {
            pattern: "fn ".to_string(),
            suggestions: vec![CompletionItem {
                label: "test".to_string(),
                kind: CompletionItemKind::Function,
                detail: None,
                documentation: None,
                insert_text: "test()".to_string(),
            }],
        };

        provider.add_completion_rule(rule);

        let params = CompletionParams {
            language: "rust".to_string(),
            file_path: "src/main.rs".to_string(),
            position: Position {
                line: 10,
                character: 5,
            },
            context: "fn test".to_string(),
        };

        let result = provider.get_completions(&params).await;
        assert!(result.is_ok());
        assert_eq!(result.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn test_get_diagnostics_with_matching_rule() {
        let mut provider = ConfiguredRulesProvider::new("rust".to_string());
        let rule = DiagnosticsRule {
            pattern: "unused".to_string(),
            diagnostics: vec![Diagnostic {
                range: Range {
                    start: Position {
                        line: 0,
                        character: 0,
                    },
                    end: Position {
                        line: 0,
                        character: 0,
                    },
                },
                severity: DiagnosticSeverity::Warning,
                message: "unused variable".to_string(),
                source: "configured-rules".to_string(),
            }],
        };

        provider.add_diagnostics_rule(rule);

        let params = DiagnosticsParams {
            language: "rust".to_string(),
            file_path: "src/main.rs".to_string(),
            source: "let unused = 5;".to_string(),
        };

        let result = provider.get_diagnostics(&params).await;
        assert!(result.is_ok());
        assert_eq!(result.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn test_is_available() {
        let provider = ConfiguredRulesProvider::new("rust".to_string());
        assert!(provider.is_available("rust"));
        assert!(!provider.is_available("typescript"));
    }

    const RULES_YAML: &str = r#"
completions:
  - pattern: "fn "
    suggestions:
      - label: "main"
        kind: "Function"
        detail: "entry"
        documentation: "docs"
        insertText: "main() {}"
      - label: "plain"
      - kind: "function"
  - suggestions: []
diagnostics:
  - pattern: "unwrap"
    diagnostics:
      - message: "avoid unwrap"
        severity: "ERROR"
        source: "lint"
      - message: "defaults"
      - severity: "warning"
hovers:
  - pattern: "Vec"
    contents: "A vector"
  - pattern: "no-contents"
definitions:
  - pattern: "foo"
    file: "src/foo.rs"
    line: 7
    character: 3
  - pattern: "bar"
    file: "src/bar.rs"
  - pattern: "nofile"
"#;

    fn assert_loaded(p: &ConfiguredRulesProvider) {
        assert_eq!(p.language, "rust");
        assert_eq!(p.completion_rules.len(), 1);
        let rule = &p.completion_rules[0];
        assert_eq!(rule.pattern, "fn ");
        assert_eq!(rule.suggestions.len(), 2);
        assert_eq!(rule.suggestions[0].label, "main");
        assert_eq!(rule.suggestions[0].kind, CompletionItemKind::Function);
        assert_eq!(rule.suggestions[0].detail.as_deref(), Some("entry"));
        assert_eq!(rule.suggestions[0].documentation.as_deref(), Some("docs"));
        assert_eq!(rule.suggestions[0].insert_text, "main() {}");
        assert_eq!(rule.suggestions[1].kind, CompletionItemKind::Text);
        assert_eq!(rule.suggestions[1].insert_text, "plain");
        assert!(rule.suggestions[1].detail.is_none());

        assert_eq!(p.diagnostics_rules.len(), 1);
        let diags = &p.diagnostics_rules[0].diagnostics;
        assert_eq!(diags.len(), 2);
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert_eq!(diags[0].source, "lint");
        assert_eq!(diags[1].severity, DiagnosticSeverity::Information);
        assert_eq!(diags[1].source, "configured-rules");

        assert_eq!(p.hover_rules.len(), 1);
        assert_eq!(p.hover_rules[0].hover.contents, "A vector");
        assert!(p.hover_rules[0].hover.range.is_none());

        assert_eq!(p.definition_rules.len(), 2);
        let loc = &p.definition_rules[0].location;
        assert_eq!(loc.file_path, "src/foo.rs");
        assert_eq!(
            loc.range.start,
            Position {
                line: 7,
                character: 3
            }
        );
        assert_eq!(
            loc.range.end,
            Position {
                line: 7,
                character: 3
            }
        );
        let loc = &p.definition_rules[1].location;
        assert_eq!(
            loc.range.start,
            Position {
                line: 0,
                character: 0
            }
        );
    }

    #[tokio::test]
    async fn test_load_from_yaml_parses_all_rule_kinds() {
        let p = ConfiguredRulesProvider::load_from_yaml("rust".to_string(), RULES_YAML)
            .await
            .unwrap();
        assert_loaded(&p);
    }

    #[tokio::test]
    async fn test_load_from_json_parses_all_rule_kinds() {
        let value: serde_yaml::Value = serde_yaml::from_str(RULES_YAML).unwrap();
        let json = serde_json::to_string(&value).unwrap();
        let p = ConfiguredRulesProvider::load_from_json("rust".to_string(), &json)
            .await
            .unwrap();
        assert_loaded(&p);
    }

    #[tokio::test]
    async fn test_load_invalid_input_is_config_error() {
        let err = ConfiguredRulesProvider::load_from_yaml("rust".to_string(), "a: [unclosed")
            .await
            .err()
            .unwrap();
        assert!(matches!(&err, IdeError::ConfigError(m) if m.contains("Failed to parse YAML")));
        let err = ConfiguredRulesProvider::load_from_json("rust".to_string(), "{nope")
            .await
            .err()
            .unwrap();
        assert!(matches!(&err, IdeError::ConfigError(m) if m.contains("Failed to parse JSON")));
    }

    #[tokio::test]
    async fn test_load_empty_config_has_no_rules() {
        let p = ConfiguredRulesProvider::load_from_yaml("go".to_string(), "other: 1")
            .await
            .unwrap();
        assert!(p.completion_rules.is_empty());
        assert!(p.diagnostics_rules.is_empty());
        assert!(p.hover_rules.is_empty());
        assert!(p.definition_rules.is_empty());
        let p = ConfiguredRulesProvider::load_from_json("go".to_string(), "{}")
            .await
            .unwrap();
        assert!(p.completion_rules.is_empty());
    }

    #[test]
    fn test_parse_rules_missing_fields_are_errors() {
        let v = |s: &str| serde_yaml::from_str::<serde_yaml::Value>(s).unwrap();
        let msg = |e: IdeError| e.to_string();
        assert!(
            msg(ConfiguredRulesProvider::parse_completion_rule(&v("a: 1")).unwrap_err())
                .contains("pattern")
        );
        assert!(
            msg(ConfiguredRulesProvider::parse_diagnostics_rule(&v("a: 1")).unwrap_err())
                .contains("pattern")
        );
        assert!(
            msg(ConfiguredRulesProvider::parse_hover_rule(&v("a: 1")).unwrap_err())
                .contains("pattern")
        );
        assert!(
            msg(ConfiguredRulesProvider::parse_hover_rule(&v("pattern: x")).unwrap_err())
                .contains("contents")
        );
        assert!(
            msg(ConfiguredRulesProvider::parse_definition_rule(&v("a: 1")).unwrap_err())
                .contains("pattern")
        );
        assert!(
            msg(ConfiguredRulesProvider::parse_definition_rule(&v("pattern: x")).unwrap_err())
                .contains("file")
        );
    }

    #[test]
    fn test_parse_completion_kind_all_variants() {
        use CompletionItemKind as K;
        let table = [
            ("text", K::Text),
            ("Method", K::Method),
            ("function", K::Function),
            ("constructor", K::Constructor),
            ("field", K::Field),
            ("variable", K::Variable),
            ("class", K::Class),
            ("interface", K::Interface),
            ("module", K::Module),
            ("property", K::Property),
            ("unit", K::Unit),
            ("value", K::Value),
            ("enum", K::Enum),
            ("keyword", K::Keyword),
            ("snippet", K::Snippet),
            ("color", K::Color),
            ("file", K::File),
            ("reference", K::Reference),
            ("folder", K::Folder),
            ("EnumMember", K::EnumMember),
            ("constant", K::Constant),
            ("struct", K::Struct),
            ("event", K::Event),
            ("operator", K::Operator),
            ("typeparameter", K::TypeParameter),
        ];
        for (s, k) in table {
            assert_eq!(
                ConfiguredRulesProvider::parse_completion_kind(s),
                Some(k),
                "{s}"
            );
        }
    }

    #[test]
    fn test_parse_severity_all_variants() {
        let p = ConfiguredRulesProvider::parse_severity;
        assert_eq!(p("INFO"), Some(DiagnosticSeverity::Information));
        assert_eq!(p("information"), Some(DiagnosticSeverity::Information));
        assert_eq!(p("hint"), Some(DiagnosticSeverity::Hint));
        assert_eq!(p(""), None);
    }

    #[tokio::test]
    async fn test_non_matching_rules_and_none_results() {
        let p = ConfiguredRulesProvider::load_from_yaml("rust".to_string(), RULES_YAML)
            .await
            .unwrap();
        let params = CompletionParams {
            language: "rust".to_string(),
            file_path: "a.rs".to_string(),
            position: Position {
                line: 0,
                character: 0,
            },
            context: "let x".to_string(),
        };
        assert!(p.get_completions(&params).await.unwrap().is_empty());
        let params = DiagnosticsParams {
            language: "rust".to_string(),
            file_path: "a.rs".to_string(),
            source: "fine".to_string(),
        };
        assert!(p.get_diagnostics(&params).await.unwrap().is_empty());
        let params = DiagnosticsParams {
            language: "rust".to_string(),
            file_path: "a.rs".to_string(),
            source: "x.unwrap()".to_string(),
        };
        assert_eq!(p.get_diagnostics(&params).await.unwrap().len(), 2);

        let hover = HoverParams {
            language: "rust".to_string(),
            file_path: "a.rs".to_string(),
            position: Position {
                line: 0,
                character: 0,
            },
        };
        assert!(p.get_hover(&hover).await.unwrap().is_none());
        let def = DefinitionParams {
            language: "rust".to_string(),
            file_path: "a.rs".to_string(),
            position: Position {
                line: 0,
                character: 0,
            },
        };
        assert!(p.get_definition(&def).await.unwrap().is_none());
        assert_eq!(p.name(), "configured-rules");
    }

    async fn source_file(content: &str) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.rs");
        tokio::fs::write(&path, content).await.unwrap();
        let path = path.to_string_lossy().to_string();
        (dir, path)
    }

    fn pos(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    async fn rules_provider() -> ConfiguredRulesProvider {
        ConfiguredRulesProvider::load_from_yaml("rust".to_string(), RULES_YAML)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn test_get_hover_returns_rule_under_cursor() {
        let p = rules_provider().await;
        let (_dir, file_path) = source_file("let a = 1;\nlet v: Vec<u8> = foo();\n").await;
        let hover = |position| HoverParams {
            language: "rust".to_string(),
            file_path: file_path.clone(),
            position,
        };

        let found = p.get_hover(&hover(pos(1, 8))).await.unwrap().unwrap();
        assert_eq!(found.contents, "A vector");

        assert!(p.get_hover(&hover(pos(1, 0))).await.unwrap().is_none());
        assert!(p.get_hover(&hover(pos(0, 8))).await.unwrap().is_none());
        assert!(p.get_hover(&hover(pos(9, 0))).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn test_get_definition_returns_rule_location_under_cursor() {
        let p = rules_provider().await;
        let (_dir, file_path) = source_file("let a = 1;\nlet v: Vec<u8> = foo();\n").await;
        let def = |position| DefinitionParams {
            language: "rust".to_string(),
            file_path: file_path.clone(),
            position,
        };

        let loc = p.get_definition(&def(pos(1, 17))).await.unwrap().unwrap();
        assert_eq!(loc.file_path, "src/foo.rs");
        assert_eq!(loc.range.start, pos(7, 3));

        assert!(p.get_definition(&def(pos(1, 4))).await.unwrap().is_none());
        assert!(p.get_definition(&def(pos(0, 17))).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn test_get_hover_and_definition_missing_file_is_none() {
        let p = rules_provider().await;
        let missing = "/nonexistent/dir/a.rs".to_string();
        let hover = HoverParams {
            language: "rust".to_string(),
            file_path: missing.clone(),
            position: pos(0, 0),
        };
        let def = DefinitionParams {
            language: "rust".to_string(),
            file_path: missing,
            position: pos(0, 0),
        };
        assert!(p.get_hover(&hover).await.unwrap().is_none());
        assert!(p.get_definition(&def).await.unwrap().is_none());
    }
}
