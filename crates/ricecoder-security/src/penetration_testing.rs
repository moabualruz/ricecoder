use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
    time::Duration,
};

use regex::Regex;
use url::Url;

use serde::{Deserialize, Serialize};

/// Penetration test result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PenetrationTestResult {
    pub test_name: String,
    pub target: String,
    pub vulnerabilities_found: Vec<PenetrationVulnerability>,
    pub test_duration: std::time::Duration,
    pub success: bool,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Vulnerability found during penetration testing
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PenetrationVulnerability {
    pub vulnerability_type: PenetrationTestType,
    pub severity: crate::vulnerability::VulnerabilitySeverity,
    pub description: String,
    pub proof_of_concept: String,
    pub remediation: String,
    pub cwe_id: Option<String>,
}

/// Types of penetration tests
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PenetrationTestType {
    SqlInjection,
    Xss,
    Csrf,
    CommandInjection,
    PathTraversal,
    AuthenticationBypass,
    AuthorizationBypass,
    SessionFixation,
    InsecureDirectObjectReferences,
    SecurityMisconfiguration,
    SensitiveDataExposure,
    XmlExternalEntity,
    BrokenAccessControl,
    CryptographicFailures,
    Injection,
}

/// SQL injection test result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlInjectionTestResult {
    pub vulnerable_endpoints: Vec<String>,
    pub injection_payloads: Vec<String>,
    pub extracted_data: HashMap<String, Vec<String>>,
}

/// XSS test result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XssTestResult {
    pub vulnerable_endpoints: Vec<String>,
    pub xss_payloads: Vec<String>,
    pub execution_contexts: Vec<String>,
}

/// CSRF test result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CsrfTestResult {
    pub vulnerable_endpoints: Vec<String>,
    pub missing_tokens: Vec<String>,
    pub weak_tokens: Vec<String>,
}

/// Penetration testing engine trait
#[async_trait::async_trait]
pub trait PenetrationTester: Send + Sync {
    /// Run SQL injection tests
    async fn test_sql_injection(&self, target_url: &str) -> anyhow::Result<SqlInjectionTestResult>;

    /// Run XSS tests
    async fn test_xss(&self, target_url: &str) -> anyhow::Result<XssTestResult>;

    /// Run CSRF tests
    async fn test_csrf(&self, target_url: &str) -> anyhow::Result<CsrfTestResult>;

    /// Run comprehensive penetration test suite
    async fn run_full_penetration_test(
        &self,
        target_url: &str,
    ) -> anyhow::Result<Vec<PenetrationTestResult>>;
}

/// Default penetration tester implementation
/// Maximum response body size inspected per probe
const MAX_BODY_BYTES: usize = 1024 * 1024;

/// Default penetration tester: sends HTTP probes to the target URL and inspects the responses
pub struct DefaultPenetrationTester {
    client: reqwest::Client,
}

impl DefaultPenetrationTester {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .expect("static HTTP client configuration is valid");
        Self { client }
    }
}

impl Default for DefaultPenetrationTester {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PenetrationTester for DefaultPenetrationTester {
    async fn test_sql_injection(&self, target_url: &str) -> anyhow::Result<SqlInjectionTestResult> {
        let mut vulnerable_endpoints = Vec::new();
        let mut injection_payloads = Vec::new();
        let mut extracted_data = HashMap::new();

        // Common SQL injection payloads
        let payloads = vec![
            "' OR '1'='1",
            "' OR '1'='1' --",
            "'",
            "' UNION SELECT * FROM users --",
            "admin' --",
            "' OR 1=1 --",
            "') OR ('1'='1",
        ];

        let baseline = self.fetch(Url::parse(target_url)?).await?.body;
        for payload in payloads {
            for probe in self.probe_payload(target_url, payload, "id").await? {
                if let Some(signature) = self.sql_injection_evidence(&baseline, &probe) {
                    vulnerable_endpoints.push(probe.url.to_string());
                    injection_payloads.push(payload.to_string());
                    extracted_data
                        .entry(payload.to_string())
                        .or_insert_with(Vec::new)
                        .push(format!("database error signature: {signature}"));
                }
            }
        }

        Ok(SqlInjectionTestResult {
            vulnerable_endpoints,
            injection_payloads,
            extracted_data,
        })
    }

    async fn test_xss(&self, target_url: &str) -> anyhow::Result<XssTestResult> {
        let mut vulnerable_endpoints = Vec::new();
        let mut xss_payloads = Vec::new();
        let mut execution_contexts = Vec::new();

        // Common XSS payloads
        let payloads = vec![
            "<script>alert('XSS')</script>",
            "<img src=x onerror=alert('XSS')>",
            "<svg onload=alert('XSS')>",
            "javascript:alert('XSS')",
            "<iframe src=\"javascript:alert('XSS')\"></iframe>",
            "<body onload=alert('XSS')>",
            "'><script>alert('XSS')</script>",
        ];

        for payload in payloads {
            for probe in self.probe_payload(target_url, payload, "q").await? {
                // A payload echoed back unescaped in an HTML response executes in the browser.
                if probe.is_html() && probe.body.contains(payload) {
                    vulnerable_endpoints.push(probe.url.to_string());
                    xss_payloads.push(payload.to_string());
                    execution_contexts.push("HTML context".to_string());
                }
            }
        }

        Ok(XssTestResult {
            vulnerable_endpoints,
            xss_payloads,
            execution_contexts,
        })
    }

    async fn test_csrf(&self, target_url: &str) -> anyhow::Result<CsrfTestResult> {
        let mut vulnerable_endpoints = Vec::new();
        let mut missing_tokens = Vec::new();
        let mut weak_tokens = Vec::new();

        // Test for CSRF vulnerabilities
        if self.is_csrf_vulnerable(target_url).await? {
            vulnerable_endpoints.push(target_url.to_string());
            missing_tokens.push("POST form without CSRF token".to_string());
        }

        // Check for weak CSRF tokens
        if self.has_weak_csrf_token(target_url).await? {
            weak_tokens.push("Predictable CSRF token detected".to_string());
        }

        Ok(CsrfTestResult {
            vulnerable_endpoints,
            missing_tokens,
            weak_tokens,
        })
    }

    async fn run_full_penetration_test(
        &self,
        target_url: &str,
    ) -> anyhow::Result<Vec<PenetrationTestResult>> {
        let mut results = Vec::new();

        // SQL Injection test
        let sql_start = std::time::Instant::now();
        let sql_result = self.test_sql_injection(target_url).await?;
        let sql_duration = sql_start.elapsed();

        if !sql_result.vulnerable_endpoints.is_empty() {
            results.push(PenetrationTestResult {
                test_name: "SQL Injection".to_string(),
                target: target_url.to_string(),
                vulnerabilities_found: sql_result
                    .injection_payloads
                    .into_iter()
                    .map(|payload| PenetrationVulnerability {
                        vulnerability_type: PenetrationTestType::SqlInjection,
                        severity: crate::vulnerability::VulnerabilitySeverity::Critical,
                        description: format!(
                            "SQL injection vulnerability found with payload: {}",
                            payload
                        ),
                        proof_of_concept: payload.clone(),
                        remediation: "Use prepared statements or parameterized queries".to_string(),
                        cwe_id: Some("CWE-89".to_string()),
                    })
                    .collect(),
                test_duration: sql_duration,
                success: true,
                timestamp: chrono::Utc::now(),
            });
        }

        // XSS test
        let xss_start = std::time::Instant::now();
        let xss_result = self.test_xss(target_url).await?;
        let xss_duration = xss_start.elapsed();

        if !xss_result.vulnerable_endpoints.is_empty() {
            results.push(PenetrationTestResult {
                test_name: "Cross-Site Scripting (XSS)".to_string(),
                target: target_url.to_string(),
                vulnerabilities_found: xss_result
                    .xss_payloads
                    .into_iter()
                    .map(|payload| PenetrationVulnerability {
                        vulnerability_type: PenetrationTestType::Xss,
                        severity: crate::vulnerability::VulnerabilitySeverity::High,
                        description: format!("XSS vulnerability found with payload: {}", payload),
                        proof_of_concept: payload.clone(),
                        remediation: "Sanitize user input and use Content Security Policy"
                            .to_string(),
                        cwe_id: Some("CWE-79".to_string()),
                    })
                    .collect(),
                test_duration: xss_duration,
                success: true,
                timestamp: chrono::Utc::now(),
            });
        }

        // CSRF test
        let csrf_start = std::time::Instant::now();
        let csrf_result = self.test_csrf(target_url).await?;
        let csrf_duration = csrf_start.elapsed();

        if !csrf_result.vulnerable_endpoints.is_empty() {
            results.push(PenetrationTestResult {
                test_name: "Cross-Site Request Forgery (CSRF)".to_string(),
                target: target_url.to_string(),
                vulnerabilities_found: vec![PenetrationVulnerability {
                    vulnerability_type: PenetrationTestType::Csrf,
                    severity: crate::vulnerability::VulnerabilitySeverity::High,
                    description: "CSRF vulnerability detected".to_string(),
                    proof_of_concept: "Missing or weak CSRF token".to_string(),
                    remediation: "Implement proper CSRF tokens and validation".to_string(),
                    cwe_id: Some("CWE-352".to_string()),
                }],
                test_duration: csrf_duration,
                success: true,
                timestamp: chrono::Utc::now(),
            });
        }

        // Additional security tests
        results.extend(self.run_additional_security_tests(target_url).await?);

        Ok(results)
    }
}

const SQL_ERROR_SIGNATURES: &[&str] = &[
    "you have an error in your sql syntax",
    "sqlstate",
    "unclosed quotation mark",
    "quoted string not properly terminated",
    "syntax error at or near",
    "sqlite3::",
    "sqlite error",
    "mysql_fetch",
    "ora-00933",
    "ora-01756",
    "pg_query()",
    "odbc sql server driver",
];

const PATH_TRAVERSAL_PAYLOADS: &[&str] = &[
    "../../../../../../etc/passwd",
    "..%2f..%2f..%2f..%2f..%2fetc%2fpasswd",
    "..\\..\\..\\..\\..\\windows\\win.ini",
];

const PATH_TRAVERSAL_SIGNATURES: &[&str] = &["root:x:0:0", "for 16-bit app support"];

/// Shell command whose output (`RCPROBE42`) differs from its echoed source text.
const COMMAND_INJECTION_PAYLOADS: &[&str] = &[
    ";echo RCPROBE$((6*7))",
    "|echo RCPROBE$((6*7))",
    "$(echo RCPROBE$((6*7)))",
    "`echo RCPROBE$((6*7))`",
];
const COMMAND_INJECTION_MARKER: &str = "RCPROBE42";

static FORM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<form\b([^>]*)>(.*?)</form>").unwrap());
static INPUT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<input\b[^>]*>").unwrap());
static POST_METHOD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)method\s*=\s*["']?post"#).unwrap());
static TOKEN_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)name\s*=\s*["']?[\w-]*(csrf|xsrf|authenticity_token|_token|antiforgery|anti-forgery)"#)
        .unwrap()
});
static VALUE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)value\s*=\s*["']([^"']*)["']"#).unwrap());

/// A fetched probe response
struct Probe {
    url: Url,
    content_type: String,
    body: String,
}

impl Probe {
    fn is_html(&self) -> bool {
        self.content_type.is_empty() || self.content_type.contains("html")
    }
}

impl DefaultPenetrationTester {
    async fn fetch(&self, url: Url) -> anyhow::Result<Probe> {
        let response = self.client.get(url.clone()).send().await?;
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut body = response.text().await?;
        if body.len() > MAX_BODY_BYTES {
            let mut end = MAX_BODY_BYTES;
            while !body.is_char_boundary(end) {
                end -= 1;
            }
            body.truncate(end);
        }
        Ok(Probe {
            url,
            content_type,
            body,
        })
    }

    /// Build one URL per query parameter of the target with the payload as its value.
    /// A target without query parameters is probed through `default_param`.
    fn injection_urls(
        target_url: &str,
        payload: &str,
        default_param: &str,
    ) -> anyhow::Result<Vec<Url>> {
        let target = Url::parse(target_url)?;
        let pairs: Vec<(String, String)> = target
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        if pairs.is_empty() {
            let mut url = target;
            url.query_pairs_mut().append_pair(default_param, payload);
            return Ok(vec![url]);
        }

        Ok((0..pairs.len())
            .map(|injected| {
                let mut url = target.clone();
                url.query_pairs_mut()
                    .clear()
                    .extend_pairs(pairs.iter().enumerate().map(|(i, (k, v))| {
                        (k.as_str(), if i == injected { payload } else { v.as_str() })
                    }));
                url
            })
            .collect())
    }

    /// Probe every injection point with a payload, returning the responses
    async fn probe_payload(
        &self,
        target_url: &str,
        payload: &str,
        default_param: &str,
    ) -> anyhow::Result<Vec<Probe>> {
        let mut probes = Vec::new();
        for url in Self::injection_urls(target_url, payload, default_param)? {
            probes.push(self.fetch(url).await?);
        }
        Ok(probes)
    }

    /// Returns the first matching signature, if the target shows one for this payload
    fn sql_injection_evidence(&self, baseline: &str, probe: &Probe) -> Option<&'static str> {
        let baseline = baseline.to_ascii_lowercase();
        let body = probe.body.to_ascii_lowercase();
        SQL_ERROR_SIGNATURES
            .iter()
            .find(|sig| body.contains(**sig) && !baseline.contains(**sig))
            .copied()
    }

    /// Fetch the CSRF tokens of every state-changing form and report forms without one.
    async fn csrf_forms(&self, target_url: &str) -> anyhow::Result<(usize, Vec<String>)> {
        let probe = self.fetch(Url::parse(target_url)?).await?;
        let mut unprotected = 0;
        let mut tokens = Vec::new();
        for form in FORM_RE.captures_iter(&probe.body) {
            if !POST_METHOD_RE.is_match(&form[1]) {
                continue;
            }
            let token_input = INPUT_RE
                .find_iter(&form[2])
                .map(|m| m.as_str())
                .find(|input| TOKEN_NAME_RE.is_match(input));
            match token_input {
                None => unprotected += 1,
                Some(input) => {
                    if let Some(value) = VALUE_RE.captures(input) {
                        tokens.push(value[1].to_string());
                    }
                }
            }
        }
        Ok((unprotected, tokens))
    }

    fn is_weak_token(token: &str) -> bool {
        let distinct = token.chars().collect::<HashSet<_>>().len();
        token.len() < 16 || distinct < 6 || token.chars().all(|c| c.is_ascii_digit())
    }

    async fn is_csrf_vulnerable(&self, target_url: &str) -> anyhow::Result<bool> {
        Ok(self.csrf_forms(target_url).await?.0 > 0)
    }

    async fn has_weak_csrf_token(&self, target_url: &str) -> anyhow::Result<bool> {
        let (_, first) = self.csrf_forms(target_url).await?;
        if first.iter().any(|t| Self::is_weak_token(t)) {
            return Ok(true);
        }
        // Independent requests carry no session, so a repeated token is not per-session random.
        let (_, second) = self.csrf_forms(target_url).await?;
        Ok(!first.is_empty() && first == second)
    }

    async fn run_additional_security_tests(
        &self,
        target_url: &str,
    ) -> anyhow::Result<Vec<PenetrationTestResult>> {
        let mut results = Vec::new();

        // Test for command injection
        let cmd_injection_result = self.test_command_injection(target_url).await?;
        if cmd_injection_result.vulnerable {
            results.push(PenetrationTestResult {
                test_name: "Command Injection".to_string(),
                target: target_url.to_string(),
                vulnerabilities_found: vec![PenetrationVulnerability {
                    vulnerability_type: PenetrationTestType::CommandInjection,
                    severity: crate::vulnerability::VulnerabilitySeverity::Critical,
                    description: "Command injection vulnerability detected".to_string(),
                    proof_of_concept: cmd_injection_result.payload,
                    remediation: "Validate and sanitize user input, use safe APIs".to_string(),
                    cwe_id: Some("CWE-78".to_string()),
                }],
                test_duration: cmd_injection_result.duration,
                success: true,
                timestamp: chrono::Utc::now(),
            });
        }

        // Test for path traversal
        let path_traversal_result = self.test_path_traversal(target_url).await?;
        if path_traversal_result.vulnerable {
            results.push(PenetrationTestResult {
                test_name: "Path Traversal".to_string(),
                target: target_url.to_string(),
                vulnerabilities_found: vec![PenetrationVulnerability {
                    vulnerability_type: PenetrationTestType::PathTraversal,
                    severity: crate::vulnerability::VulnerabilitySeverity::High,
                    description: "Path traversal vulnerability detected".to_string(),
                    proof_of_concept: path_traversal_result.payload,
                    remediation: "Validate file paths and use allowlists".to_string(),
                    cwe_id: Some("CWE-22".to_string()),
                }],
                test_duration: path_traversal_result.duration,
                success: true,
                timestamp: chrono::Utc::now(),
            });
        }

        Ok(results)
    }

    async fn test_command_injection(
        &self,
        target_url: &str,
    ) -> anyhow::Result<CommandInjectionResult> {
        let start = std::time::Instant::now();
        for payload in COMMAND_INJECTION_PAYLOADS {
            for probe in self.probe_payload(target_url, payload, "host").await? {
                // The marker is only the shell's output; a reflected payload spells it differently.
                if probe.body.contains(COMMAND_INJECTION_MARKER) {
                    return Ok(CommandInjectionResult {
                        vulnerable: true,
                        payload: format!("{} ({})", payload, probe.url),
                        duration: start.elapsed(),
                    });
                }
            }
        }
        Ok(CommandInjectionResult {
            vulnerable: false,
            payload: String::new(),
            duration: start.elapsed(),
        })
    }

    async fn test_path_traversal(&self, target_url: &str) -> anyhow::Result<PathTraversalResult> {
        let start = std::time::Instant::now();
        let baseline = self.fetch(Url::parse(target_url)?).await?.body;
        for payload in PATH_TRAVERSAL_PAYLOADS {
            for probe in self.probe_payload(target_url, payload, "file").await? {
                let body = probe.body.to_ascii_lowercase();
                if PATH_TRAVERSAL_SIGNATURES
                    .iter()
                    .any(|sig| body.contains(sig) && !baseline.to_ascii_lowercase().contains(sig))
                {
                    return Ok(PathTraversalResult {
                        vulnerable: true,
                        payload: format!("{} ({})", payload, probe.url),
                        duration: start.elapsed(),
                    });
                }
            }
        }
        Ok(PathTraversalResult {
            vulnerable: false,
            payload: String::new(),
            duration: start.elapsed(),
        })
    }
}

/// Command injection test result
#[derive(Debug, Clone)]
struct CommandInjectionResult {
    vulnerable: bool,
    payload: String,
    duration: std::time::Duration,
}

/// Path traversal test result
#[derive(Debug, Clone)]
struct PathTraversalResult {
    vulnerable: bool,
    payload: String,
    duration: std::time::Duration,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    type Handler = Arc<dyn Fn(&str, &HashMap<String, String>) -> String + Send + Sync>;

    /// Serve `handler` on a loopback port; it returns an HTML body per request.
    async fn serve(handler: Handler) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let handler = handler.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let target = request
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_string();
                    let parsed = url::Url::parse(&format!("http://local{target}")).unwrap();
                    let params: HashMap<String, String> = parsed
                        .query_pairs()
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect();
                    let body = handler(parsed.path(), &params);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        format!("http://{addr}/app")
    }

    fn vulnerable_app() -> Handler {
        Arc::new(|_path, params| {
            let mut body = String::from("<html><body>");
            if let Some(id) = params.get("id") {
                if id.contains('\'') {
                    body.push_str("You have an error in your SQL syntax near '");
                    body.push_str(id);
                    body.push('\'');
                }
            }
            if let Some(q) = params.get("q") {
                body.push_str(&format!("<p>Results for {q}</p>"));
            }
            if let Some(host) = params.get("host") {
                if host.contains("echo RCPROBE") {
                    body.push_str("RCPROBE42");
                }
            }
            if let Some(file) = params.get("file") {
                if file.contains("..") {
                    body.push_str("root:x:0:0:root:/root:/bin/sh");
                }
            }
            body.push_str(
                "<form method=\"POST\" action=\"/transfer\"><input name=\"amount\"></form>",
            );
            body.push_str("</body></html>");
            body
        })
    }

    fn safe_app() -> Handler {
        Arc::new(|_path, params| {
            let mut body = String::from("<html><body>");
            if let Some(q) = params.get("q") {
                let escaped = q
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
                    .replace('\'', "&#39;");
                body.push_str(&format!("<p>Results for {escaped}</p>"));
            }
            let token = format!("{:032x}", rand::random::<u128>());
            body.push_str(&format!(
                "<form method=\"POST\" action=\"/transfer\"><input type=\"hidden\" name=\"csrf_token\" value=\"{token}\"><input name=\"amount\"></form>"
            ));
            body.push_str("</body></html>");
            body
        })
    }

    #[tokio::test]
    async fn sql_injection_detected_on_vulnerable_target() {
        let url = serve(vulnerable_app()).await;
        let result = DefaultPenetrationTester::new()
            .test_sql_injection(&url)
            .await
            .unwrap();
        assert!(!result.vulnerable_endpoints.is_empty());
        assert!(!result.injection_payloads.is_empty());
    }

    #[tokio::test]
    async fn xss_detected_on_vulnerable_target() {
        let url = serve(vulnerable_app()).await;
        let result = DefaultPenetrationTester::new()
            .test_xss(&url)
            .await
            .unwrap();
        assert!(!result.vulnerable_endpoints.is_empty());
        assert!(!result.xss_payloads.is_empty());
    }

    #[tokio::test]
    async fn csrf_missing_token_detected_on_vulnerable_target() {
        let url = serve(vulnerable_app()).await;
        let result = DefaultPenetrationTester::new()
            .test_csrf(&url)
            .await
            .unwrap();
        assert!(!result.vulnerable_endpoints.is_empty());
        assert!(!result.missing_tokens.is_empty());
    }

    #[tokio::test]
    async fn csrf_weak_token_detected() {
        let url = serve(Arc::new(|_, _| {
            "<form method=\"post\"><input type=\"hidden\" name=\"csrf_token\" value=\"1234\"></form>"
                .to_string()
        }))
        .await;
        let result = DefaultPenetrationTester::new()
            .test_csrf(&url)
            .await
            .unwrap();
        assert!(result.vulnerable_endpoints.is_empty());
        assert!(!result.weak_tokens.is_empty());
    }

    #[tokio::test]
    async fn full_run_reports_all_vulnerability_classes_on_vulnerable_target() {
        let url = serve(vulnerable_app()).await;
        let results = DefaultPenetrationTester::new()
            .run_full_penetration_test(&url)
            .await
            .unwrap();
        let names: Vec<&str> = results.iter().map(|r| r.test_name.as_str()).collect();
        for expected in [
            "SQL Injection",
            "Cross-Site Scripting (XSS)",
            "Command Injection",
            "Path Traversal",
        ] {
            assert!(names.contains(&expected), "missing {expected} in {names:?}");
        }
    }

    #[tokio::test]
    async fn full_run_is_clean_on_hardened_target() {
        let url = serve(safe_app()).await;
        let results = DefaultPenetrationTester::new()
            .run_full_penetration_test(&url)
            .await
            .unwrap();
        assert!(results.is_empty(), "{results:?}");
    }

    #[tokio::test]
    async fn existing_query_parameters_are_probed() {
        let url = serve(Arc::new(|_, params| match params.get("name") {
            Some(name) if name.contains('\'') => "SQLSTATE[42000] syntax error".to_string(),
            _ => "ok".to_string(),
        }))
        .await;
        let result = DefaultPenetrationTester::new()
            .test_sql_injection(&format!("{url}?name=bob"))
            .await
            .unwrap();
        assert!(!result.vulnerable_endpoints.is_empty());
    }
}
