use std::{collections::HashMap, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use uuid::Uuid;

/// Security validation result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityValidationResult {
    pub is_safe: bool,
    pub violations: Vec<String>,
    pub score: f64,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Input validation result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputValidationResult {
    pub is_safe: bool,
    pub sanitized_input: Option<String>,
    pub violations: Vec<String>,
}

/// Authentication result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthResult {
    pub success: bool,
    pub user_id: Option<String>,
    pub token: Option<String>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// Authorization result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthzResult {
    pub allowed: bool,
    pub permissions: Vec<String>,
    pub denied_permissions: Vec<String>,
}

/// Encryption result
#[derive(Debug, Clone)]
pub struct EncryptionResult {
    pub success: bool,
    pub data: Vec<u8>,
    pub key_id: String,
}

/// API key validation result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyResult {
    pub is_valid: bool,
    pub provider: Option<String>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// Rate limit result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimitResult {
    pub allowed: bool,
    pub remaining_requests: u32,
    pub reset_time: chrono::DateTime<chrono::Utc>,
}

/// Session validation result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionValidationResult {
    pub is_valid: bool,
    pub user_id: Option<String>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    pub is_encrypted: bool,
}

/// Security validator trait
#[async_trait::async_trait]
pub trait SecurityValidator: Send + Sync {
    /// Start security validation
    async fn start_validation(&self) -> anyhow::Result<()>;

    /// Stop security validation
    async fn stop_validation(&self) -> anyhow::Result<()>;

    /// Validate input for security issues
    async fn validate_input(&self, input: &str) -> anyhow::Result<InputValidationResult>;

    /// Validate SQL input
    async fn validate_sql_input(&self, input: &str) -> anyhow::Result<String>;

    /// Validate HTML input
    async fn validate_html_input(&self, input: &str) -> anyhow::Result<String>;

    /// Validate authentication
    async fn validate_authentication(
        &self,
        username: &str,
        password: &str,
    ) -> anyhow::Result<AuthResult>;

    /// Validate authorization
    async fn validate_authorization(
        &self,
        user: &str,
        permission: &str,
    ) -> anyhow::Result<AuthzResult>;

    /// Encrypt data
    async fn encrypt_data(&self, data: &str) -> anyhow::Result<EncryptionResult>;

    /// Decrypt data
    async fn decrypt_data(&self, encrypted_data: &[u8]) -> anyhow::Result<String>;

    /// Rotate encryption keys
    async fn rotate_encryption_keys(&self) -> anyhow::Result<()>;

    /// Validate API key
    async fn validate_api_key(&self, api_key: &str) -> anyhow::Result<ApiKeyResult>;

    /// Check rate limit
    async fn check_rate_limit(&self, user: &str, action: &str) -> anyhow::Result<RateLimitResult>;

    /// Sanitize request data
    async fn sanitize_request(&self, request: &str) -> anyhow::Result<String>;

    /// Validate session integrity
    async fn validate_session_integrity(
        &self,
        session_id: &str,
    ) -> anyhow::Result<SessionValidationResult>;

    /// Validate session data protection
    async fn validate_session_data_protection(
        &self,
        session_id: &str,
    ) -> anyhow::Result<SessionValidationResult>;

    /// Set session timeout
    async fn set_session_timeout(&self, session_id: &str, timeout: Duration) -> anyhow::Result<()>;

    /// Record validation attempt
    async fn record_validation_attempt(&self, input: &str, is_safe: bool) -> anyhow::Result<()>;

    /// Get security baseline
    async fn get_security_baseline(&self) -> anyhow::Result<SecurityBaseline>;

    /// Get current security status
    async fn get_current_security_status(&self) -> anyhow::Result<SecurityStatus>;
}

/// Security baseline for regression testing
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityBaseline {
    pub vulnerability_count: u32,
    pub security_score: f64,
    pub last_updated: chrono::DateTime<chrono::Utc>,
}

/// Current security status
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityStatus {
    pub security_score: f64,
    pub vulnerability_count: u32,
    pub compliance_violations: u32,
    pub last_scan: chrono::DateTime<chrono::Utc>,
}

/// Validation attempts per key: (timestamp, succeeded)
type ValidationAttempts = HashMap<String, Vec<(chrono::DateTime<chrono::Utc>, bool)>>;

/// Security validator implementation
pub struct DefaultSecurityValidator {
    validation_attempts: RwLock<ValidationAttempts>,
    encryption_keys: RwLock<HashMap<String, Vec<u8>>>,
    rate_limits: RwLock<HashMap<String, (u32, chrono::DateTime<chrono::Utc>)>>,
    session_timeouts: RwLock<HashMap<String, chrono::DateTime<chrono::Utc>>>,
}

impl DefaultSecurityValidator {
    pub fn new() -> Self {
        Self {
            validation_attempts: RwLock::new(HashMap::new()),
            encryption_keys: RwLock::new(HashMap::new()),
            rate_limits: RwLock::new(HashMap::new()),
            session_timeouts: RwLock::new(HashMap::new()),
        }
    }
}

impl Default for DefaultSecurityValidator {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl SecurityValidator for DefaultSecurityValidator {
    async fn start_validation(&self) -> anyhow::Result<()> {
        tracing::info!("Starting security validation");
        Ok(())
    }

    async fn stop_validation(&self) -> anyhow::Result<()> {
        tracing::info!("Stopping security validation");
        Ok(())
    }

    async fn validate_input(&self, input: &str) -> anyhow::Result<InputValidationResult> {
        let mut violations = Vec::new();
        let mut is_safe = true;

        // Check for common injection patterns
        let injection_patterns = [
            r"<script[^>]*>.*?</script>", // XSS
            r"javascript:",               // JavaScript URLs
            r"on\w+\s*=",                 // Event handlers
            r"';.*--",                    // SQL injection
            r";.*rm\s",                   // Command injection
            r"\.\./",                     // Path traversal
            r"{{.*}}",                    // Template injection
        ];

        for pattern in &injection_patterns {
            if regex::Regex::new(pattern)?.is_match(input) {
                violations.push(format!(
                    "Detected potentially malicious pattern: {}",
                    pattern
                ));
                is_safe = false;
            }
        }

        // Check for suspicious keywords
        let suspicious_keywords = [
            "eval",
            "exec",
            "system",
            "shell_exec",
            "passthru",
            "proc_open",
            "DROP TABLE",
            "DELETE FROM",
            "UPDATE",
            "INSERT INTO",
            "../../../",
            "/etc/passwd",
            "/etc/shadow",
        ];

        for keyword in &suspicious_keywords {
            if input.contains(keyword) {
                violations.push(format!("Detected suspicious keyword: {}", keyword));
                is_safe = false;
            }
        }

        let sanitized_input = if is_safe {
            Some(input.to_string())
        } else {
            None
        };

        Ok(InputValidationResult {
            is_safe,
            sanitized_input,
            violations,
        })
    }

    async fn validate_authentication(
        &self,
        username: &str,
        password: &str,
    ) -> anyhow::Result<AuthResult> {
        // Simple validation - in real implementation, check against user database
        let success = !username.is_empty() && !password.is_empty() && password.len() >= 8;

        let result = AuthResult {
            success,
            user_id: if success {
                Some(username.to_string())
            } else {
                None
            },
            token: if success {
                Some(Uuid::new_v4().to_string())
            } else {
                None
            },
            expires_at: if success {
                Some(chrono::Utc::now() + chrono::Duration::hours(24))
            } else {
                None
            },
        };

        Ok(result)
    }

    async fn validate_authorization(
        &self,
        user: &str,
        permission: &str,
    ) -> anyhow::Result<AuthzResult> {
        // Simple RBAC - in real implementation, check user roles and permissions
        let allowed_permissions = match user {
            "admin" => vec![
                "read".to_string(),
                "write".to_string(),
                "delete".to_string(),
                "admin".to_string(),
            ],
            "user" => vec!["read".to_string(), "write".to_string()],
            _ => vec![],
        };

        let allowed = allowed_permissions.iter().any(|p| p == permission);

        let denied_permissions = if !allowed {
            vec![permission.to_string()]
        } else {
            vec![]
        };

        Ok(AuthzResult {
            allowed,
            permissions: allowed_permissions,
            denied_permissions,
        })
    }

    async fn encrypt_data(&self, data: &str) -> anyhow::Result<EncryptionResult> {
        use aes_gcm::{
            aead::{Aead, KeyInit},
            Aes256Gcm, Key, Nonce,
        };

        // Generate a random key for this encryption (in production, use key management)
        let key_bytes = rand::random::<[u8; 32]>();
        let key = Key::<Aes256Gcm>::from_slice(&key_bytes);
        let cipher = Aes256Gcm::new(key);
        let nonce = Nonce::from(rand::random::<[u8; 12]>()); // 96-bit nonce

        let ciphertext = cipher
            .encrypt(&nonce, data.as_bytes())
            .map_err(|e| anyhow::anyhow!("Encryption failed: {}", e))?;

        let key_id = format!("key-{}", Uuid::new_v4());
        let key_id_len =
            u8::try_from(key_id.len()).map_err(|_| anyhow::anyhow!("Key id too long"))?;

        // Layout: key id length (1 byte) | key id | nonce (12 bytes) | ciphertext
        let mut encrypted_data = vec![key_id_len];
        encrypted_data.extend_from_slice(key_id.as_bytes());
        encrypted_data.extend_from_slice(&nonce);
        encrypted_data.extend_from_slice(&ciphertext);

        // Store key for decryption (in production, use proper key management)
        self.encryption_keys
            .write()
            .await
            .insert(key_id.clone(), key_bytes.to_vec());

        Ok(EncryptionResult {
            success: true,
            data: encrypted_data,
            key_id,
        })
    }

    async fn decrypt_data(&self, encrypted_data: &[u8]) -> anyhow::Result<String> {
        use aes_gcm::{
            aead::{Aead, KeyInit},
            Aes256Gcm, Key, Nonce,
        };

        let (&key_id_len, rest) = encrypted_data
            .split_first()
            .ok_or_else(|| anyhow::anyhow!("Invalid encrypted data"))?;
        let key_id_len = key_id_len as usize;
        if rest.len() < key_id_len + 12 {
            return Err(anyhow::anyhow!("Invalid encrypted data"));
        }
        let (key_id, rest) = rest.split_at(key_id_len);
        let key_id =
            std::str::from_utf8(key_id).map_err(|_| anyhow::anyhow!("Invalid encrypted data"))?;
        let (nonce, ciphertext) = rest.split_at(12);
        let nonce = Nonce::from_slice(nonce);

        let keys = self.encryption_keys.read().await;
        let key_bytes = keys
            .get(key_id)
            .ok_or_else(|| anyhow::anyhow!("Unknown encryption key: {}", key_id))?;
        let key = Key::<Aes256Gcm>::from_slice(key_bytes);
        let cipher = Aes256Gcm::new(key);

        let plaintext = cipher
            .decrypt(nonce, ciphertext)
            .map_err(|e| anyhow::anyhow!("Decryption failed: {}", e))?;

        String::from_utf8(plaintext)
            .map_err(|e| anyhow::anyhow!("Invalid UTF-8 in decrypted data: {}", e))
    }

    async fn rotate_encryption_keys(&self) -> anyhow::Result<()> {
        let mut keys = self.encryption_keys.write().await;
        keys.clear();
        tracing::info!("Encryption keys rotated");
        Ok(())
    }

    async fn validate_api_key(&self, api_key: &str) -> anyhow::Result<ApiKeyResult> {
        // Simple validation - check format and length
        let is_valid = api_key.starts_with("sk-") && api_key.len() >= 20;

        let provider = if is_valid {
            if api_key.contains("openai") {
                Some("openai".to_string())
            } else if api_key.contains("anthropic") {
                Some("anthropic".to_string())
            } else {
                Some("unknown".to_string())
            }
        } else {
            None
        };

        Ok(ApiKeyResult {
            is_valid,
            provider,
            expires_at: None, // Not implemented in this simple version
        })
    }

    async fn check_rate_limit(&self, user: &str, action: &str) -> anyhow::Result<RateLimitResult> {
        let mut rate_limits = self.rate_limits.write().await;
        let key = format!("{}:{}", user, action);

        let (current_count, reset_time) = rate_limits
            .entry(key.clone())
            .or_insert((0, chrono::Utc::now() + chrono::Duration::minutes(1)));

        let now = chrono::Utc::now();
        if now > *reset_time {
            *current_count = 0;
            *reset_time = now + chrono::Duration::minutes(1);
        }

        let allowed = *current_count < 10; // 10 requests per minute
        if allowed {
            *current_count += 1;
        }

        Ok(RateLimitResult {
            allowed,
            remaining_requests: if allowed { 10 - *current_count } else { 0 },
            reset_time: *reset_time,
        })
    }

    async fn sanitize_request(&self, request: &str) -> anyhow::Result<String> {
        let mut sanitized = request.to_string();

        // Remove script tags
        sanitized = regex::Regex::new(r"<script[^>]*>.*?</script>")?
            .replace_all(&sanitized, "")
            .to_string();

        // Remove javascript: URLs
        sanitized = regex::Regex::new(r"javascript:")?
            .replace_all(&sanitized, "")
            .to_string();

        // Remove event handlers
        sanitized = regex::Regex::new(r"on\w+\s*=")?
            .replace_all(&sanitized, "")
            .to_string();

        // Remove SQL injection patterns
        sanitized = regex::Regex::new(r"';.*--")?
            .replace_all(&sanitized, "")
            .to_string();

        // Remove path traversal
        sanitized = regex::Regex::new(r"\.\./")?
            .replace_all(&sanitized, "")
            .to_string();

        Ok(sanitized)
    }

    async fn validate_session_integrity(
        &self,
        session_id: &str,
    ) -> anyhow::Result<SessionValidationResult> {
        let timeouts = self.session_timeouts.read().await;
        let now = chrono::Utc::now();

        let is_valid = if let Some(expires_at) = timeouts.get(session_id) {
            now < *expires_at
        } else {
            true // No timeout set
        };

        Ok(SessionValidationResult {
            is_valid,
            user_id: Some(session_id.to_string()),
            expires_at: timeouts.get(session_id).cloned(),
            is_encrypted: true, // Assume encrypted
        })
    }

    async fn validate_session_data_protection(
        &self,
        _session_id: &str,
    ) -> anyhow::Result<SessionValidationResult> {
        // In a real implementation, check if session data is properly encrypted
        Ok(SessionValidationResult {
            is_valid: true,
            user_id: Some("test_user".to_string()),
            expires_at: Some(chrono::Utc::now() + chrono::Duration::hours(1)),
            is_encrypted: true,
        })
    }

    async fn set_session_timeout(&self, session_id: &str, timeout: Duration) -> anyhow::Result<()> {
        let mut timeouts = self.session_timeouts.write().await;
        timeouts.insert(
            session_id.to_string(),
            chrono::Utc::now() + chrono::Duration::from_std(timeout)?,
        );
        Ok(())
    }

    async fn record_validation_attempt(&self, input: &str, is_safe: bool) -> anyhow::Result<()> {
        let mut attempts = self.validation_attempts.write().await;
        let entry = attempts.entry(input.to_string()).or_insert_with(Vec::new);
        entry.push((chrono::Utc::now(), is_safe));
        Ok(())
    }

    async fn get_security_baseline(&self) -> anyhow::Result<SecurityBaseline> {
        Ok(SecurityBaseline {
            vulnerability_count: 0,
            security_score: 95.0,
            last_updated: chrono::Utc::now(),
        })
    }

    async fn get_current_security_status(&self) -> anyhow::Result<SecurityStatus> {
        Ok(SecurityStatus {
            security_score: 95.0,
            vulnerability_count: 0,
            compliance_violations: 0,
            last_scan: chrono::Utc::now(),
        })
    }

    async fn validate_sql_input(&self, input: &str) -> anyhow::Result<String> {
        // Basic SQL injection prevention
        let sanitized = input
            .replace("'", "''")
            .replace(";", "")
            .replace("--", "")
            .replace("/*", "")
            .replace("*/", "");
        Ok(sanitized)
    }

    async fn validate_html_input(&self, input: &str) -> anyhow::Result<String> {
        // Basic HTML sanitization
        let sanitized = input
            .replace("<script", "&lt;script")
            .replace("</script>", "&lt;/script&gt;")
            .replace("<", "&lt;")
            .replace(">", "&gt;");
        Ok(sanitized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn decrypt_round_trips_with_multiple_stored_keys() {
        let validator = DefaultSecurityValidator::new();
        let first = validator.encrypt_data("first secret").await.unwrap();
        let second = validator.encrypt_data("second secret").await.unwrap();
        assert_ne!(first.key_id, second.key_id);

        assert_eq!(
            validator.decrypt_data(&first.data).await.unwrap(),
            "first secret"
        );
        assert_eq!(
            validator.decrypt_data(&second.data).await.unwrap(),
            "second secret"
        );
    }

    #[tokio::test]
    async fn ciphertext_embeds_the_key_id() {
        let validator = DefaultSecurityValidator::new();
        let result = validator.encrypt_data("data").await.unwrap();
        let id = result.key_id.as_bytes();
        assert_eq!(result.data[0] as usize, id.len());
        assert_eq!(&result.data[1..1 + id.len()], id);
    }

    #[tokio::test]
    async fn decrypt_fails_for_unknown_key_id() {
        let validator = DefaultSecurityValidator::new();
        let result = validator.encrypt_data("data").await.unwrap();
        validator.rotate_encryption_keys().await.unwrap();
        let err = validator.decrypt_data(&result.data).await.unwrap_err();
        assert!(err.to_string().contains("Unknown encryption key"), "{err}");
    }

    #[tokio::test]
    async fn decrypt_rejects_malformed_input() {
        let validator = DefaultSecurityValidator::new();
        assert!(validator.decrypt_data(&[]).await.is_err());
        assert!(validator.decrypt_data(&[200, 1, 2, 3]).await.is_err());
    }
}
