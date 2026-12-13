//! Continuous security monitoring and compliance validation pipeline

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use ricecoder_monitoring::{
    compliance::{AuditLogger, ComplianceEngine},
    types::{ComplianceConfig, ComplianceStatus},
};
use ricecoder_updates::{
    checker::UpdateChecker, error::UpdateError, models::UpdateCheckResult, policy::UpdatePolicy,
};
use semver::Version;
use tokio::{sync::mpsc, time};

use super::types::*;

/// Source of update information, injectable so the pipeline can be tested offline
#[async_trait::async_trait]
pub trait UpdateSource: Send + Sync {
    /// Check whether an update is available
    async fn check(&self) -> Result<UpdateCheckResult, UpdateError>;
}

#[async_trait::async_trait]
impl UpdateSource for UpdateChecker {
    async fn check(&self) -> Result<UpdateCheckResult, UpdateError> {
        self.check_for_updates().await
    }
}

/// Security monitoring pipeline for continuous security monitoring and compliance
pub struct SecurityMonitoringPipeline {
    config: SecurityMonitoringConfig,
    compliance_engine: Arc<Mutex<ComplianceEngine>>,
    audit_logger: Arc<Mutex<AuditLogger>>,
    update_checker: Arc<dyn UpdateSource>,
    shutdown_tx: Option<mpsc::Sender<()>>,
    monitoring_task: Option<tokio::task::JoinHandle<()>>,
}

impl SecurityMonitoringPipeline {
    /// Create a new security monitoring pipeline
    pub fn new(config: SecurityMonitoringConfig) -> Self {
        let update_checker = UpdateChecker::new(
            UpdatePolicy::default(),
            "https://updates.ricecoder.com".to_string(),
            Version::parse("0.1.0").unwrap(),
        );
        Self::with_update_source(config, Arc::new(update_checker))
    }

    /// Create a pipeline that uses the given update source
    pub fn with_update_source(
        config: SecurityMonitoringConfig,
        update_checker: Arc<dyn UpdateSource>,
    ) -> Self {
        let compliance_config = ComplianceConfig {
            enabled: config.enabled,
            standards: config.standards.clone(),
            reporting_interval: config.compliance_check_interval,
            audit_log_retention: chrono::TimeDelta::seconds(86400 * 2555), // 7 years
        };

        Self {
            config,
            compliance_engine: Arc::new(Mutex::new(ComplianceEngine::new(compliance_config))),
            audit_logger: Arc::new(Mutex::new(AuditLogger::new(chrono::TimeDelta::seconds(
                86400 * 2555,
            )))),
            update_checker,
            shutdown_tx: None,
            monitoring_task: None,
        }
    }

    /// Start the security monitoring pipeline
    pub async fn start(&mut self) -> Result<(), ContinuousImprovementError> {
        if !self.config.enabled {
            return Ok(());
        }

        tracing::info!("Starting security monitoring pipeline");

        self.compliance_engine
            .lock()
            .unwrap()
            .start()
            .await
            .map_err(|e| ContinuousImprovementError::SecurityMonitoringError(e.to_string()))?;

        let (shutdown_tx, mut shutdown_rx) = mpsc::channel(1);
        self.shutdown_tx = Some(shutdown_tx);

        let monitoring_interval = self.config.monitoring_interval;
        let compliance_check_interval = self.config.compliance_check_interval;
        let update_check_interval = self.config.update_check_interval;
        let standards = self.config.standards.clone();
        let compliance_engine = Arc::clone(&self.compliance_engine);
        let audit_logger = Arc::clone(&self.audit_logger);
        let update_checker = Arc::clone(&self.update_checker);

        let task = tokio::spawn(async move {
            let mut monitoring_interval_timer =
                time::interval(monitoring_interval.to_std().unwrap());
            let mut compliance_interval_timer =
                time::interval(compliance_check_interval.to_std().unwrap());
            let mut update_interval_timer = time::interval(update_check_interval.to_std().unwrap());

            loop {
                tokio::select! {
                    _ = monitoring_interval_timer.tick() => {
                        if let Err(e) = Self::perform_security_monitoring(&audit_logger).await {
                            tracing::error!("Security monitoring failed: {}", e);
                        }
                    }
                    _ = compliance_interval_timer.tick() => {
                        if let Err(e) = Self::perform_compliance_checks(&compliance_engine, &standards).await {
                            tracing::error!("Compliance checks failed: {}", e);
                        }
                    }
                    _ = update_interval_timer.tick() => {
                        if let Err(e) = Self::check_security_updates(update_checker.as_ref()).await {
                            tracing::error!("Security update check failed: {}", e);
                        }
                    }
                    _ = shutdown_rx.recv() => {
                        tracing::info!("Security monitoring pipeline task shutting down");
                        break;
                    }
                }
            }
        });

        self.monitoring_task = Some(task);
        tracing::info!("Security monitoring pipeline started");
        Ok(())
    }

    /// Stop the security monitoring pipeline
    pub async fn stop(&mut self) -> Result<(), ContinuousImprovementError> {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(()).await;
        }

        if let Some(task) = self.monitoring_task.take() {
            let _ = task.await;
        }

        self.compliance_engine
            .lock()
            .unwrap()
            .stop()
            .await
            .map_err(|e| ContinuousImprovementError::SecurityMonitoringError(e.to_string()))?;

        tracing::info!("Security monitoring pipeline stopped");
        Ok(())
    }

    /// Log security event
    pub fn log_security_event(
        &self,
        event_type: &str,
        user_id: Option<String>,
        resource: &str,
        action: &str,
        details: HashMap<String, serde_json::Value>,
    ) {
        self.audit_logger
            .lock()
            .unwrap()
            .log_event(event_type, user_id, resource, action, details);
    }

    /// Get security insights
    pub async fn get_insights(&self) -> Result<SecurityInsights, ContinuousImprovementError> {
        let compliance_summary = self
            .compliance_engine
            .lock()
            .unwrap()
            .get_compliance_summary();

        // Get compliance status
        let compliance_status = compliance_summary.standards_status;

        // Get security vulnerabilities (simplified)
        let security_vulnerabilities = vec![
            "Outdated dependency: serde 1.0.100".to_string(),
            "Potential SQL injection in query builder".to_string(),
        ];

        // Get update status (simplified)
        let update_status = HashMap::from([
            ("ricecoder-core".to_string(), "up-to-date".to_string()),
            ("ricecoder-mcp".to_string(), "update available".to_string()),
            ("ricecoder-security".to_string(), "up-to-date".to_string()),
        ]);

        // Get audit findings (simplified)
        let audit_findings = vec![
            "Multiple failed login attempts".to_string(),
            "Unauthorized access to sensitive data".to_string(),
        ];

        Ok(SecurityInsights {
            compliance_status,
            security_vulnerabilities,
            update_status,
            audit_findings,
        })
    }

    /// Health check
    pub async fn health_check(&self) -> ComponentHealth {
        // Simple health check - in real implementation would check actual status
        ComponentHealth::Healthy
    }

    /// Perform security monitoring
    async fn perform_security_monitoring(
        audit_logger: &Mutex<AuditLogger>,
    ) -> Result<(), ContinuousImprovementError> {
        tracing::info!("Performing security monitoring");

        // Clean up old audit events
        audit_logger.lock().unwrap().cleanup_old_events();

        // Check for suspicious activities (simplified)
        let suspicious_activities = Self::detect_suspicious_activities();

        if !suspicious_activities.is_empty() {
            tracing::warn!(
                "Suspicious activities detected: {:?}",
                suspicious_activities
            );

            for activity in suspicious_activities {
                audit_logger.lock().unwrap().log_event(
                    "suspicious_activity",
                    None,
                    "system",
                    "detected",
                    HashMap::from([
                        ("activity".to_string(), serde_json::Value::String(activity)),
                        (
                            "severity".to_string(),
                            serde_json::Value::String("high".to_string()),
                        ),
                    ]),
                );
            }
        }

        tracing::info!("Security monitoring complete");
        Ok(())
    }

    /// Perform compliance checks
    async fn perform_compliance_checks(
        compliance_engine: &Mutex<ComplianceEngine>,
        standards: &[String],
    ) -> Result<(), ContinuousImprovementError> {
        tracing::info!(
            "Performing compliance checks for standards: {:?}",
            standards
        );

        for standard in standards {
            // Generate compliance report (simplified - would run actual checks)
            let reports = compliance_engine
                .lock()
                .unwrap()
                .get_compliance_reports(Some(standard), Some(1));

            if let Some(report) = reports.first() {
                tracing::info!(
                    "Compliance check for {}: {} ({:.1}% score)",
                    standard,
                    if report.status == ComplianceStatus::Pass {
                        "PASS"
                    } else {
                        "FAIL"
                    },
                    (report
                        .findings
                        .iter()
                        .filter(|f| f.status == ComplianceStatus::Pass)
                        .count() as f64
                        / report.findings.len() as f64)
                        * 100.0
                );
            }
        }

        tracing::info!("Compliance checks complete");
        Ok(())
    }

    /// Check for security updates
    async fn check_security_updates(
        update_checker: &dyn UpdateSource,
    ) -> Result<(), ContinuousImprovementError> {
        tracing::info!("Checking for security updates");

        let result = update_checker
            .check()
            .await
            .map_err(|e| ContinuousImprovementError::SecurityMonitoringError(e.to_string()))?;

        if result.update_available {
            tracing::warn!(
                "Update available: {:?} (current {})",
                result.latest_version,
                result.current_version
            );
        }

        tracing::info!("Security update check complete");
        Ok(())
    }

    /// Detect suspicious activities (simplified)
    fn detect_suspicious_activities() -> Vec<String> {
        // In real implementation, this would analyze logs for suspicious patterns
        // For now, return empty
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct CountingSource {
        calls: AtomicUsize,
        fail: bool,
    }

    #[async_trait::async_trait]
    impl UpdateSource for CountingSource {
        async fn check(&self) -> Result<UpdateCheckResult, UpdateError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return Err(UpdateError::Config {
                    message: "offline".to_string(),
                });
            }
            Ok(UpdateCheckResult {
                update_available: false,
                latest_version: None,
                current_version: Version::new(0, 1, 0),
                release_info: None,
                checked_at: chrono::Utc::now(),
                next_check: chrono::Utc::now(),
            })
        }
    }

    #[tokio::test]
    async fn check_security_updates_runs_the_check() {
        let source = CountingSource {
            calls: AtomicUsize::new(0),
            fail: false,
        };
        SecurityMonitoringPipeline::check_security_updates(&source)
            .await
            .unwrap();
        assert_eq!(source.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn check_security_updates_propagates_check_errors() {
        let source = CountingSource {
            calls: AtomicUsize::new(0),
            fail: true,
        };
        let err = SecurityMonitoringPipeline::check_security_updates(&source)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            ContinuousImprovementError::SecurityMonitoringError(_)
        ));
    }
}
