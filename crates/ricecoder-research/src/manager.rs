//! Research manager - central coordinator for analysis operations

use std::{collections::HashMap, path::Path, sync::Arc};

#[cfg(feature = "parsers")]
use ricecoder_parsers::CodeParser;
#[cfg(feature = "patterns")]
use ricecoder_patterns::PatternDetector;
use tracing::{debug, info, warn};

use crate::{
    error::ResearchError, models::ProjectContext, project_analyzer::ProjectAnalyzer,
    reference_tracker::ReferenceTracker, relevance_scorer::RelevanceScorer,
    search_engine::SearchEngine, semantic_index::SemanticIndex,
    standards_detector::StandardsDetector,
};

/// Central coordinator for core research operations
///
// The ResearchManager orchestrates core analysis components and manages the research lifecycle.
/// It provides the main public API for research queries with MCP integration.
#[derive(Debug)]
pub struct ResearchManager {
    /// Project analyzer for detecting project type and structure
    project_analyzer: Arc<ProjectAnalyzer>,
    /// Standards detector for extracting conventions
    standards_detector: Arc<StandardsDetector>,
    /// Semantic index for code understanding
    semantic_index: Arc<SemanticIndex>,
    /// Search engine for code and documentation search
    search_engine: Arc<SearchEngine>,
    /// Reference tracker for symbol relationships
    reference_tracker: Arc<ReferenceTracker>,
    /// Relevance scorer for ranking results
    relevance_scorer: Arc<RelevanceScorer>,
    /// Parser for code analysis (optional until ricecoder-parsers is stable)
    #[cfg(feature = "parsers")]
    parser: Option<Arc<dyn CodeParser>>,
    /// Pattern detector for architectural and design patterns (optional until ricecoder-patterns is stable)
    #[cfg(feature = "patterns")]
    pattern_detector: Option<Arc<PatternDetector>>,
}

/// Builder for ResearchManager with optional dependency injection
#[derive(Debug, Default)]
pub struct ResearchManagerBuilder {
    project_analyzer: Option<Arc<ProjectAnalyzer>>,
    standards_detector: Option<Arc<StandardsDetector>>,
    semantic_index: Option<Arc<SemanticIndex>>,
    search_engine: Option<Arc<SearchEngine>>,
    reference_tracker: Option<Arc<ReferenceTracker>>,
    relevance_scorer: Option<Arc<RelevanceScorer>>,
    #[cfg(feature = "parsers")]
    parser: Option<Arc<dyn CodeParser>>,
    #[cfg(feature = "patterns")]
    pattern_detector: Option<Arc<PatternDetector>>,
}

impl ResearchManagerBuilder {
    /// Create a new builder
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the project analyzer
    pub fn project_analyzer(mut self, analyzer: Arc<ProjectAnalyzer>) -> Self {
        self.project_analyzer = Some(analyzer);
        self
    }

    /// Set the standards detector
    pub fn standards_detector(mut self, detector: Arc<StandardsDetector>) -> Self {
        self.standards_detector = Some(detector);
        self
    }

    /// Set the semantic index
    pub fn semantic_index(mut self, index: Arc<SemanticIndex>) -> Self {
        self.semantic_index = Some(index);
        self
    }

    /// Set the search engine
    pub fn search_engine(mut self, engine: Arc<SearchEngine>) -> Self {
        self.search_engine = Some(engine);
        self
    }

    /// Set the reference tracker
    pub fn reference_tracker(mut self, tracker: Arc<ReferenceTracker>) -> Self {
        self.reference_tracker = Some(tracker);
        self
    }

    /// Set the relevance scorer
    pub fn relevance_scorer(mut self, scorer: Arc<RelevanceScorer>) -> Self {
        self.relevance_scorer = Some(scorer);
        self
    }

    /// Set the parser (optional)
    #[cfg(feature = "parsers")]
    pub fn parser(mut self, parser: Arc<dyn CodeParser>) -> Self {
        self.parser = Some(parser);
        self
    }

    /// Set the pattern detector (optional)
    #[cfg(feature = "patterns")]
    pub fn pattern_detector(mut self, detector: Arc<PatternDetector>) -> Self {
        self.pattern_detector = Some(detector);
        self
    }

    /// Build ResearchManager, using defaults for any unset dependencies
    pub fn build(self) -> ResearchManager {
        let semantic_index = self
            .semantic_index
            .unwrap_or_else(|| Arc::new(SemanticIndex::new()));

        ResearchManager {
            project_analyzer: self
                .project_analyzer
                .unwrap_or_else(|| Arc::new(ProjectAnalyzer::new())),
            standards_detector: self
                .standards_detector
                .unwrap_or_else(|| Arc::new(StandardsDetector::new())),
            semantic_index: Arc::clone(&semantic_index),
            search_engine: self
                .search_engine
                .unwrap_or_else(|| Arc::new(SearchEngine::new((*semantic_index).clone()))),
            reference_tracker: self
                .reference_tracker
                .unwrap_or_else(|| Arc::new(ReferenceTracker)),
            relevance_scorer: self
                .relevance_scorer
                .unwrap_or_else(|| Arc::new(RelevanceScorer::new())),
            #[cfg(feature = "parsers")]
            parser: self.parser,
            #[cfg(feature = "patterns")]
            pattern_detector: self.pattern_detector,
        }
    }
}

impl Default for ResearchManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ResearchManager {
    /// Create a new builder for ResearchManager
    pub fn builder() -> ResearchManagerBuilder {
        ResearchManagerBuilder::new()
    }

    /// Create a new ResearchManager with default configuration
    pub fn new() -> Self {
        Self::builder().build()
    }

    /// Create a new ResearchManager with default dependencies (alias for new())
    pub fn with_defaults() -> Self {
        Self::new()
    }

    /// Create a new ResearchManager with parser support
    #[cfg(feature = "parsers")]
    pub fn with_parser(parser: Arc<dyn CodeParser>) -> Self {
        let semantic_index = Arc::new(SemanticIndex::new());
        #[cfg(feature = "patterns")]
        let pattern_detector = Arc::new(PatternDetector::new(Arc::clone(&parser)));

        ResearchManager {
            project_analyzer: Arc::new(ProjectAnalyzer::new()),
            standards_detector: Arc::new(StandardsDetector::new()),
            semantic_index: Arc::clone(&semantic_index),
            search_engine: Arc::new(SearchEngine::new((*semantic_index).clone())),
            reference_tracker: Arc::new(ReferenceTracker),
            relevance_scorer: Arc::new(RelevanceScorer::new()),
            parser: Some(parser),
            #[cfg(feature = "patterns")]
            pattern_detector: Some(pattern_detector),
        }
    }

    /// Create a new ResearchManager with custom components
    pub fn with_components(
        project_analyzer: ProjectAnalyzer,
        standards_detector: StandardsDetector,
        semantic_index: SemanticIndex,
        search_engine: SearchEngine,
        reference_tracker: ReferenceTracker,
        relevance_scorer: RelevanceScorer,
    ) -> Self {
        ResearchManager {
            project_analyzer: Arc::new(project_analyzer),
            standards_detector: Arc::new(standards_detector),
            semantic_index: Arc::new(semantic_index),
            search_engine: Arc::new(search_engine),
            reference_tracker: Arc::new(reference_tracker),
            relevance_scorer: Arc::new(relevance_scorer),
            #[cfg(feature = "parsers")]
            parser: None,
            #[cfg(feature = "patterns")]
            pattern_detector: None,
        }
    }

    /// Analyze a project and gather core research context
    ///
    /// This method performs core analysis:
    /// 1. Detect project type and structure
    /// 2. Build semantic index for code understanding
    /// 3. Detect standards and conventions
    /// 4. Initialize search and reference tracking
    ///
    /// # Arguments
    ///
    /// * `root` - Root path of the project to analyze
    ///
    /// # Returns
    ///
    /// A `ProjectContext` containing core analysis information, or a `ResearchError`
    pub async fn analyze_project(&self, root: &Path) -> Result<ProjectContext, ResearchError> {
        // Verify project exists
        if !root.exists() {
            return Err(ResearchError::ProjectNotFound {
                path: root.to_path_buf(),
                reason: "Directory does not exist or is not accessible".to_string(),
            });
        }

        debug!("Starting core project analysis for {:?}", root);

        // 1. Detect project type
        debug!("Step 1: Detecting project type");
        let project_type = self.project_analyzer.detect_type(root).map_err(|e| {
            warn!("Failed to detect project type: {}", e);
            e
        })?;
        debug!("Detected project type: {:?}", project_type);

        // 2. Analyze project structure
        debug!("Step 2: Analyzing project structure");
        let structure = self.project_analyzer.analyze_structure(root).map_err(|e| {
            warn!("Failed to analyze project structure: {}", e);
            e
        })?;
        debug!("Found {} source directories", structure.source_dirs.len());

        let languages = self.project_analyzer.detect_languages(root)?;
        let frameworks = self.project_analyzer.identify_frameworks(root)?;
        let dependencies = self.project_analyzer.identify_dependencies(root);
        let architectural_style = if ["domain", "application", "infrastructure"]
            .iter()
            .all(|layer| root.join("src").join(layer).is_dir())
        {
            crate::models::ArchitecturalStyle::Layered
        } else if !languages.is_empty() {
            crate::models::ArchitecturalStyle::Monolithic
        } else {
            crate::models::ArchitecturalStyle::Unknown
        };

        // 3. Detect patterns
        debug!("Step 3: Detecting architectural and design patterns");
        #[cfg(feature = "patterns")]
        let patterns = if let Some(detector) = &self.pattern_detector {
            detector.detect(root).await.unwrap_or_default()
        } else {
            debug!("Pattern detector not available, skipping pattern detection");
            vec![]
        };
        #[cfg(not(feature = "patterns"))]
        let patterns = {
            debug!("Pattern detection feature not enabled, skipping pattern detection");
            vec![]
        };
        debug!("Detected {} patterns", patterns.len());

        // 4. Detect standards and conventions
        debug!("Step 4: Detecting standards and conventions");
        let standards = self.standards_detector.detect(&[root]).unwrap_or_default();
        debug!("Detected standards profile");

        // 5. Build semantic index
        debug!("Step 5: Building semantic index");
        // Initialize semantic index (would be populated during indexing)

        // 6. Build final context with core information
        debug!("Step 6: Building project context");
        let context = ProjectContext {
            project_type,
            languages,
            frameworks,
            structure,
            patterns,
            dependencies,
            architectural_intent: crate::models::ArchitecturalIntent {
                style: architectural_style,
                principles: vec![],
                constraints: vec![],
                decisions: vec![],
            }, // Architectural analysis moved to separate crate
            standards,
        };

        info!(
            "Core project analysis completed successfully for {:?}",
            root
        );
        Ok(context)
    }

    /// Search the codebase using the search engine
    pub fn search(
        &self,
        query: &str,
        options: &crate::search_engine::SearchOptions,
    ) -> Vec<crate::models::SearchResult> {
        self.search_engine.search_by_name(query, options)
    }

    /// Get relevance score for search results
    pub fn score_relevance(&self, results: &mut [crate::models::SearchResult], query: &str) {
        // Convert SearchResults to symbols for scoring
        let symbols: Vec<_> = results.iter().map(|r| r.symbol.clone()).collect();
        let scores = self.relevance_scorer.score_symbols(&symbols, query);

        // Update results with scores
        for (i, (_, score)) in scores.iter().enumerate() {
            if let Some(result) = results.get_mut(i) {
                result.relevance = *score;
            }
        }
    }

    /// Track references in code
    pub fn track_references(
        &self,
        file_path: &Path,
        _content: &str,
    ) -> Result<crate::reference_tracker::ReferenceTrackingResult, ResearchError> {
        // This would use the semantic index to track references
        // For now, return a basic result
        Ok(crate::reference_tracker::ReferenceTrackingResult {
            references_by_symbol: HashMap::new(),
            references_by_file: HashMap::from([(file_path.to_path_buf(), vec![])]),
        })
    }

    /// Get semantic index for advanced queries
    pub fn semantic_index(&self) -> &SemanticIndex {
        &self.semantic_index
    }

    /// Get reference tracker
    pub fn reference_tracker(&self) -> &ReferenceTracker {
        &self.reference_tracker
    }

    /// Get parser (if available)
    #[cfg(feature = "parsers")]
    pub fn parser(&self) -> Option<&Arc<dyn CodeParser>> {
        self.parser.as_ref()
    }

    /// Get pattern detector (if available)
    #[cfg(feature = "patterns")]
    pub fn pattern_detector(&self) -> Option<&Arc<PatternDetector>> {
        self.pattern_detector.as_ref()
    }
}
