// Comprehensive monitoring and audit logging system
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use chrono::{DateTime, Utc};
use serde::{Serialize, Deserialize};
use tracing::{info, warn, error, debug};
use uuid::Uuid;

/// Configuration for the monitoring system
#[derive(Debug, Clone)]
pub struct MonitoringConfig {
    pub enable_performance_tracking: bool,
    pub enable_audit_logging: bool,
    pub max_completed_operations: usize,
    /// How many audit entries to keep in memory. With an `audit_log_path` this
    /// caps only the cache: older entries stay in the file and are read back
    /// from it. Without one, entries past the cap are dropped.
    pub max_audit_entries: usize,
    pub min_tracking_duration_ms: u64,
    /// Append-only JSON Lines file that every audit entry is written to before
    /// it is cached. Entries already in the file are loaded on startup, so they
    /// survive a restart. `None` keeps the audit log in memory only.
    pub audit_log_path: Option<PathBuf>,
}

impl Default for MonitoringConfig {
    fn default() -> Self {
        Self {
            enable_performance_tracking: true,
            enable_audit_logging: true,
            max_completed_operations: 1000,
            max_audit_entries: 10000,
            min_tracking_duration_ms: 100,
            audit_log_path: None,
        }
    }
}

/// Types of audit operations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AuditOperationType {
    DataAccess,
    DataModification,
    SchemaChange,
    SystemConfiguration,
}

/// Results of audit operations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AuditResult {
    Success,
    PartialSuccess(String),
    Failure(String),
}

/// Status of an operation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum OperationStatus {
    InProgress,
    Completed,
    Failed,
}

/// Performance metrics for an operation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceMetric {
    pub operation_id: String,
    pub operation_name: String,
    pub status: OperationStatus,
    pub start_time: DateTime<Utc>,
    pub end_time: Option<DateTime<Utc>>,
    pub duration_ms: Option<u64>,
    pub records_processed: Option<u64>,
    pub throughput: Option<f64>, // records per second
    pub metadata: HashMap<String, String>,
}

/// Audit log entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub operation_type: AuditOperationType,
    pub resource_type: String,
    pub resource_id: String,
    pub action: String,
    pub result: AuditResult,
    pub details: HashMap<String, String>,
    pub user_id: Option<String>,
}

/// System statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemStats {
    pub active_operations: usize,
    pub completed_operations: usize,
    pub total_operations: usize,
    pub successful_operations: usize,
    pub failed_operations: usize,
    pub avg_duration_ms: f64,
    pub total_records_processed: u64,
    pub audit_entries: usize,
}

/// Operation tracker for monitoring individual operations
pub struct OperationTracker {
    pub operation_id: String,
    pub operation_name: String,
    pub start_time: DateTime<Utc>,
    pub metadata: Arc<Mutex<HashMap<String, String>>>,
    pub monitoring_system: Arc<MonitoringSystem>,
}

impl OperationTracker {
    /// Mark operation as successfully completed
    pub async fn complete_success(&self) -> Result<(), String> {
        let duration = Utc::now().signed_duration_since(self.start_time);
        let duration_ms = duration.num_milliseconds() as u64;
        
        info!(
            operation_id = %self.operation_id,
            operation_name = %self.operation_name,
            duration_ms = duration_ms,
            "Operation completed successfully"
        );
        
        self.monitoring_system.complete_operation(
            &self.operation_id,
            OperationStatus::Completed,
            Some(duration_ms),
        ).await;
        
        Ok(())
    }
    
    /// Mark operation as failed
    pub async fn complete_failure(&self, error: &str) -> Result<(), String> {
        let duration = Utc::now().signed_duration_since(self.start_time);
        let duration_ms = duration.num_milliseconds() as u64;
        
        error!(
            operation_id = %self.operation_id,
            operation_name = %self.operation_name,
            duration_ms = duration_ms,
            error = error,
            "Operation failed"
        );
        
        self.monitoring_system.complete_operation(
            &self.operation_id,
            OperationStatus::Failed,
            Some(duration_ms),
        ).await;
        
        Ok(())
    }
    
    /// Add metadata to the operation
    pub async fn add_metadata(&self, key: &str, value: &str) -> Result<(), String> {
        if let Ok(mut metadata) = self.metadata.lock() {
            metadata.insert(key.to_string(), value.to_string());
            debug!(
                operation_id = %self.operation_id,
                key = key,
                value = value,
                "Added operation metadata"
            );
        }
        Ok(())
    }
    
    /// Update operation progress
    pub async fn update_progress(&self, processed: u64, total: Option<u64>) -> Result<(), String> {
        let progress_info = if let Some(total) = total {
            format!("{}/{} ({:.1}%)", processed, total, (processed as f64 / total as f64) * 100.0)
        } else {
            format!("{} processed", processed)
        };
        
        debug!(
            operation_id = %self.operation_id,
            processed = processed,
            total = ?total,
            "Operation progress updated: {}", progress_info
        );
        
        self.monitoring_system.update_operation_progress(
            &self.operation_id,
            processed,
            total,
        ).await;
        
        Ok(())
    }
}

/// Append-only audit file, one JSON-encoded [`AuditEntry`] per line.
struct AuditSink {
    path: PathBuf,
    file: File,
    /// The file may end in a partial line: a crash cut the last write short,
    /// or a failed `write_all` left a prefix behind. The next entry must start
    /// on its own line instead of being glued onto the fragment.
    torn: bool,
}

impl AuditSink {
    /// Open (or create) the file and load the newest `keep` entries in it,
    /// along with the count of every entry it holds.
    ///
    /// A line that does not parse is skipped with a warning rather than failing
    /// the open: the likeliest cause is a write cut short by a crash, and one
    /// torn entry must not cost the rest of the log.
    fn open(path: &Path, keep: usize) -> io::Result<(Self, VecDeque<AuditEntry>, usize)> {
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(path)?;
        let (entries, total) = read_audit_tail(path, keep)?;

        let mut torn = false;
        if file.seek(SeekFrom::End(0))? > 0 {
            file.seek(SeekFrom::End(-1))?;
            let mut last = [0u8; 1];
            file.read_exact(&mut last)?;
            torn = last[0] != b'\n';
        }

        Ok((Self { path: path.to_path_buf(), file, torn }, entries, total))
    }

    /// Write one entry and sync it to disk before returning.
    fn append(&mut self, entry: &AuditEntry) -> io::Result<()> {
        let mut line = Vec::new();
        if self.torn {
            line.push(b'\n');
        }
        serde_json::to_writer(&mut line, entry)?;
        line.push(b'\n');
        // Until the whole line is down, assume a prefix of it may be.
        self.torn = true;
        self.file.write_all(&line)?;
        self.torn = false;
        self.file.sync_data()
    }
}

/// Stream the file, keeping only the newest `keep` entries, and count every
/// entry that parses. Lines are split on bytes so a line cut inside a UTF-8
/// character is skipped like any other malformed line.
fn read_audit_tail(path: &Path, keep: usize) -> io::Result<(VecDeque<AuditEntry>, usize)> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut tail = VecDeque::new();
    let mut total = 0;
    let mut line = Vec::new();
    let mut number = 0;
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        number += 1;
        if line.trim_ascii().is_empty() {
            continue;
        }
        match serde_json::from_slice(&line) {
            Ok(entry) => {
                total += 1;
                tail.push_back(entry);
                if tail.len() > keep {
                    tail.pop_front();
                }
            }
            Err(e) => warn!(
                path = %path.display(),
                line = number,
                error = %e,
                "Skipping unreadable audit log line"
            ),
        }
    }
    Ok((tail, total))
}

/// Audit entries: a capped cache of the most recent ones, plus the durable
/// sink when one is configured. One lock covers both so the file and the cache
/// always agree on order.
struct AuditLog {
    recent: VecDeque<AuditEntry>,
    total: usize,
    sink: Option<AuditSink>,
}

/// Main monitoring system
pub struct MonitoringSystem {
    config: MonitoringConfig,
    active_operations: Arc<Mutex<HashMap<String, PerformanceMetric>>>,
    completed_operations: Arc<Mutex<Vec<PerformanceMetric>>>,
    audit_log: Arc<Mutex<AuditLog>>,
}

impl MonitoringSystem {
    /// Create a new monitoring system with configuration.
    ///
    /// If `audit_log_path` cannot be opened this logs an error and keeps the
    /// audit log in memory only; use [`MonitoringSystem::open`] to fail instead.
    pub fn new(config: MonitoringConfig) -> Self {
        match Self::open(config.clone()) {
            Ok(system) => system,
            Err(e) => {
                error!(
                    path = ?config.audit_log_path,
                    error = %e,
                    "Cannot open the audit log file; audit entries will be kept in memory only"
                );
                Self::open(MonitoringConfig { audit_log_path: None, ..config })
                    .expect("a memory-only monitoring system opens no file")
            }
        }
    }

    /// Create a new monitoring system, opening `audit_log_path` if one is set
    /// and loading the entries already in it.
    pub fn open(config: MonitoringConfig) -> io::Result<Self> {
        info!("Initializing monitoring system with config: {:?}", config);

        let (sink, recent, total) = match &config.audit_log_path {
            Some(path) => {
                let (sink, recent, total) = AuditSink::open(path, config.max_audit_entries)?;
                (Some(sink), recent, total)
            }
            None => (None, VecDeque::new(), 0),
        };

        Ok(Self {
            config,
            active_operations: Arc::new(Mutex::new(HashMap::new())),
            completed_operations: Arc::new(Mutex::new(Vec::new())),
            audit_log: Arc::new(Mutex::new(AuditLog { recent, total, sink })),
        })
    }

    /// Another handle on the same state, for an [`OperationTracker`] to report
    /// back into.
    fn share(&self) -> Self {
        Self {
            config: self.config.clone(),
            active_operations: Arc::clone(&self.active_operations),
            completed_operations: Arc::clone(&self.completed_operations),
            audit_log: Arc::clone(&self.audit_log),
        }
    }
    
    /// Start tracking a new operation
    pub async fn start_operation(&self, operation_name: &str) -> OperationTracker {
        let operation_id = Uuid::new_v4().to_string();
        let start_time = Utc::now();
        
        if self.config.enable_performance_tracking {
            let metric = PerformanceMetric {
                operation_id: operation_id.clone(),
                operation_name: operation_name.to_string(),
                status: OperationStatus::InProgress,
                start_time,
                end_time: None,
                duration_ms: None,
                records_processed: None,
                throughput: None,
                metadata: HashMap::new(),
            };
            
            if let Ok(mut active) = self.active_operations.lock() {
                active.insert(operation_id.clone(), metric);
            }
        }
        
        info!(
            operation_id = %operation_id,
            operation_name = operation_name,
            "Started operation tracking"
        );
        
        OperationTracker {
            operation_id,
            operation_name: operation_name.to_string(),
            start_time,
            metadata: Arc::new(Mutex::new(HashMap::new())),
            monitoring_system: Arc::new(self.share()),
        }
    }
    
    /// Complete an operation
    async fn complete_operation(
        &self,
        operation_id: &str,
        status: OperationStatus,
        duration_ms: Option<u64>,
    ) {
        if !self.config.enable_performance_tracking {
            return;
        }
        
        let mut metric = None;
        
        // Remove from active operations
        if let Ok(mut active) = self.active_operations.lock() {
            metric = active.remove(operation_id);
        }
        
        if let Some(mut metric) = metric {
            metric.status = status;
            metric.end_time = Some(Utc::now());
            metric.duration_ms = duration_ms;
            
            // Calculate throughput if records were processed
            if let (Some(duration), Some(records)) = (duration_ms, metric.records_processed) {
                if duration > 0 {
                    metric.throughput = Some((records as f64) / (duration as f64 / 1000.0));
                }
            }
            
            // Add to completed operations (with size limit)
            if let Ok(mut completed) = self.completed_operations.lock() {
                completed.push(metric);
                
                // Maintain size limit
                if completed.len() > self.config.max_completed_operations {
                    completed.remove(0);
                }
            }
        }
    }
    
    /// Update operation progress
    async fn update_operation_progress(
        &self,
        operation_id: &str,
        processed: u64,
        _total: Option<u64>,
    ) {
        if !self.config.enable_performance_tracking {
            return;
        }
        
        if let Ok(mut active) = self.active_operations.lock() {
            if let Some(metric) = active.get_mut(operation_id) {
                metric.records_processed = Some(processed);
            }
        }
    }
    
    /// Log an audit entry
    pub async fn log_audit_entry(
        &self,
        operation_type: AuditOperationType,
        resource_type: &str,
        resource_id: &str,
        action: &str,
        result: AuditResult,
        details: HashMap<String, String>,
        user_id: Option<String>,
    ) -> Result<(), String> {
        if !self.config.enable_audit_logging {
            return Ok(());
        }
        
        let entry = AuditEntry {
            id: Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            operation_type: operation_type.clone(),
            resource_type: resource_type.to_string(),
            resource_id: resource_id.to_string(),
            action: action.to_string(),
            result: result.clone(),
            details,
            user_id,
        };
        
        // Log the audit entry
        match &result {
            AuditResult::Success => {
                info!(
                    audit_id = %entry.id,
                    operation_type = ?operation_type,
                    resource_type = resource_type,
                    resource_id = resource_id,
                    action = action,
                    "Audit: {} {} on {} - SUCCESS", action, resource_type, resource_id
                );
            }
            AuditResult::PartialSuccess(msg) => {
                warn!(
                    audit_id = %entry.id,
                    operation_type = ?operation_type,
                    resource_type = resource_type,
                    resource_id = resource_id,
                    action = action,
                    message = msg,
                    "Audit: {} {} on {} - PARTIAL SUCCESS: {}", action, resource_type, resource_id, msg
                );
            }
            AuditResult::Failure(msg) => {
                error!(
                    audit_id = %entry.id,
                    operation_type = ?operation_type,
                    resource_type = resource_type,
                    resource_id = resource_id,
                    action = action,
                    error = msg,
                    "Audit: {} {} on {} - FAILURE: {}", action, resource_type, resource_id, msg
                );
            }
        }
        
        let mut audit_log = self
            .audit_log
            .lock()
            .map_err(|_| "audit log lock poisoned".to_string())?;

        // Durable first: an entry the file did not take is still cached, but
        // the caller is told it was not persisted.
        let persisted = match audit_log.sink.as_mut() {
            Some(sink) => sink.append(&entry).map_err(|e| {
                error!(
                    audit_id = %entry.id,
                    path = %sink.path.display(),
                    error = %e,
                    "Failed to persist audit entry"
                );
                format!("failed to persist audit entry {}: {}", entry.id, e)
            }),
            None => Ok(()),
        };

        audit_log.total += 1;
        audit_log.recent.push_back(entry);
        while audit_log.recent.len() > self.config.max_audit_entries {
            audit_log.recent.pop_front();
        }

        persisted
    }
    
    /// Get system statistics
    pub async fn get_system_stats(&self) -> SystemStats {
        let (active_count, completed_ops, total_records) = {
            let active_result = self.active_operations.lock();
            let completed_result = self.completed_operations.lock();
            
            match (active_result, completed_result) {
                (Ok(active), Ok(completed)) => {
                    let total_records = completed.iter()
                        .filter_map(|op| op.records_processed)
                        .sum::<u64>();
                    
                    (active.len(), completed.clone(), total_records)
                }
                _ => {
                    warn!("Failed to lock operations for stats");
                    (0, Vec::new(), 0)
                }
            }
        };
        
        let audit_count = self.audit_log.lock()
            .map(|log| log.total)
            .unwrap_or(0);
        
        let total_operations = active_count + completed_ops.len();
        let successful_operations = completed_ops.iter()
            .filter(|op| matches!(op.status, OperationStatus::Completed))
            .count();
        let failed_operations = completed_ops.iter()
            .filter(|op| matches!(op.status, OperationStatus::Failed))
            .count();
        
        let avg_duration_ms = if !completed_ops.is_empty() {
            completed_ops.iter()
                .filter_map(|op| op.duration_ms)
                .map(|d| d as f64)
                .sum::<f64>() / completed_ops.len() as f64
        } else {
            0.0
        };
        
        SystemStats {
            active_operations: active_count,
            completed_operations: completed_ops.len(),
            total_operations,
            successful_operations,
            failed_operations,
            avg_duration_ms,
            total_records_processed: total_records,
            audit_entries: audit_count,
        }
    }
    
    /// Get performance metrics with optional filtering
    pub async fn get_performance_metrics(&self, operation_filter: Option<&str>) -> Vec<PerformanceMetric> {
        let completed = match self.completed_operations.lock() {
            Ok(completed) => completed.clone(),
            Err(_) => {
                warn!("Failed to lock completed operations for metrics");
                return Vec::new();
            }
        };
        
        completed.iter()
            .filter(|metric| {
                if let Some(filter) = operation_filter {
                    metric.operation_name.contains(filter)
                } else {
                    true
                }
            })
            .cloned()
            .collect()
    }
    
    /// Get recent audit entries, newest first.
    ///
    /// Served from the in-memory cache when it holds enough; otherwise the
    /// cache is extended with older entries read back from the audit log file,
    /// so entries older than the cache are not lost to `max_audit_entries`.
    pub async fn get_recent_audit_entries(&self, limit: usize) -> Vec<AuditEntry> {
        let audit_log = match self.audit_log.lock() {
            Ok(audit_log) => audit_log,
            Err(_) => {
                warn!("Failed to lock audit log for recent entries");
                return Vec::new();
            }
        };

        if limit > audit_log.recent.len() && audit_log.total > audit_log.recent.len() {
            if let Some(sink) = &audit_log.sink {
                // The cache is the newest stretch of the log, and may hold
                // entries the file never took. Every file entry newer than the
                // oldest cached one is therefore cached too, so the file only
                // supplies what precedes the cache.
                let wanted = limit.saturating_add(audit_log.recent.len());
                match read_audit_tail(&sink.path, wanted) {
                    Ok((older, _)) => {
                        let cached: HashSet<&str> =
                            audit_log.recent.iter().map(|e| e.id.as_str()).collect();
                        return audit_log.recent.iter()
                            .rev()
                            .chain(older.iter().rev().filter(|e| !cached.contains(e.id.as_str())))
                            .take(limit)
                            .cloned()
                            .collect();
                    }
                    Err(e) => warn!(
                        path = %sink.path.display(),
                        error = %e,
                        "Failed to read the audit log file; returning cached entries only"
                    ),
                }
            }
        }

        audit_log.recent.iter()
            .rev()
            .take(limit)
            .cloned()
            .collect()
    }
}

use std::sync::OnceLock;

// Global monitoring system instance using OnceLock for thread safety
static MONITORING_SYSTEM: OnceLock<Arc<MonitoringSystem>> = OnceLock::new();

/// Initialize the global monitoring system.
///
/// Only the first call takes effect; later calls are ignored, including one made
/// after [`get_monitoring_system`] has already installed the default config.
pub fn initialize_monitoring(config: MonitoringConfig) {
    if MONITORING_SYSTEM.set(Arc::new(MonitoringSystem::new(config))).is_err() {
        debug!("Monitoring system already initialized; keeping the existing configuration");
    }
}

/// Initialize the global monitoring system, failing if `audit_log_path` cannot
/// be opened instead of falling back to an in-memory audit log.
///
/// Like [`initialize_monitoring`], only the first call takes effect.
pub fn try_initialize_monitoring(config: MonitoringConfig) -> io::Result<()> {
    let system = MonitoringSystem::open(config)?;
    if MONITORING_SYSTEM.set(Arc::new(system)).is_err() {
        debug!("Monitoring system already initialized; keeping the existing configuration");
    }
    Ok(())
}

/// Get the global monitoring system instance.
///
/// Falls back to the default configuration instead of panicking: the parser,
/// analyzer and importer all monitor their work, and a library consumer that
/// never called [`initialize_monitoring`] must not crash because of it.
pub fn get_monitoring_system() -> Arc<MonitoringSystem> {
    MONITORING_SYSTEM
        .get_or_init(|| Arc::new(MonitoringSystem::new(MonitoringConfig::default())))
        .clone()
}
#[cfg(test)]
mod tests {
    use super::*;

    fn durable_config(path: &Path, max_audit_entries: usize) -> MonitoringConfig {
        MonitoringConfig {
            max_audit_entries,
            audit_log_path: Some(path.to_path_buf()),
            ..MonitoringConfig::default()
        }
    }

    async fn log(system: &MonitoringSystem, resource_id: &str) -> Result<(), String> {
        system
            .log_audit_entry(
                AuditOperationType::DataModification,
                "document",
                resource_id,
                "write",
                AuditResult::Success,
                HashMap::new(),
                None,
            )
            .await
    }

    fn resource_ids(entries: &[AuditEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.resource_id.as_str()).collect()
    }

    #[tokio::test]
    async fn audit_entries_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");

        let system = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        for id in ["a", "b", "c"] {
            log(&system, id).await.unwrap();
        }
        drop(system);

        let restarted = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        let entries = restarted.get_recent_audit_entries(10).await;
        assert_eq!(resource_ids(&entries), ["c", "b", "a"]);
        assert_eq!(restarted.get_system_stats().await.audit_entries, 3);

        log(&restarted, "d").await.unwrap();
        let entries = restarted.get_recent_audit_entries(10).await;
        assert_eq!(resource_ids(&entries), ["d", "c", "b", "a"]);
    }

    #[tokio::test]
    async fn the_cache_cap_no_longer_loses_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");

        let system = MonitoringSystem::open(durable_config(&path, 2)).unwrap();
        for id in ["a", "b", "c", "d", "e"] {
            log(&system, id).await.unwrap();
        }

        assert_eq!(system.audit_log.lock().unwrap().recent.len(), 2);
        assert_eq!(resource_ids(&system.get_recent_audit_entries(2).await), ["e", "d"]);
        assert_eq!(
            resource_ids(&system.get_recent_audit_entries(10).await),
            ["e", "d", "c", "b", "a"]
        );
        assert_eq!(system.get_system_stats().await.audit_entries, 5);

        // A restart loads only the newest entries into the cache, and still
        // reaches the rest through the file.
        drop(system);
        let restarted = MonitoringSystem::open(durable_config(&path, 2)).unwrap();
        let cached: Vec<AuditEntry> = restarted.audit_log.lock().unwrap().recent.iter().cloned().collect();
        assert_eq!(resource_ids(&cached), ["d", "e"]);
        assert_eq!(restarted.get_recent_audit_entries(10).await.len(), 5);
    }

    #[tokio::test]
    async fn a_torn_final_line_is_skipped_and_the_next_entry_starts_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");

        let system = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        log(&system, "a").await.unwrap();
        drop(system);
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(br#"{"id":"torn","timest"#)
            .unwrap();

        let restarted = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        assert_eq!(resource_ids(&restarted.get_recent_audit_entries(10).await), ["a"]);
        log(&restarted, "b").await.unwrap();
        drop(restarted);

        let reread = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        assert_eq!(resource_ids(&reread.get_recent_audit_entries(10).await), ["b", "a"]);
    }

    #[tokio::test]
    async fn a_line_cut_inside_a_utf8_character_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");

        let system = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        log(&system, "a").await.unwrap();
        drop(system);
        let mut torn = br#"{"id":"torn","resource_id":"caf"#.to_vec();
        torn.push("é".as_bytes()[0]);
        OpenOptions::new().append(true).open(&path).unwrap().write_all(&torn).unwrap();

        let restarted = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        log(&restarted, "b").await.unwrap();
        assert_eq!(resource_ids(&restarted.get_recent_audit_entries(10).await), ["b", "a"]);
    }

    #[tokio::test]
    async fn an_append_after_a_partial_write_starts_on_its_own_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");

        let system = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        log(&system, "a").await.unwrap();
        {
            // What a `write_all` that failed partway leaves behind.
            let mut audit_log = system.audit_log.lock().unwrap();
            let sink = audit_log.sink.as_mut().unwrap();
            sink.file.write_all(br#"{"id":"partial","#).unwrap();
            sink.torn = true;
        }
        log(&system, "b").await.unwrap();
        drop(system);

        let reread = MonitoringSystem::open(durable_config(&path, 100)).unwrap();
        assert_eq!(resource_ids(&reread.get_recent_audit_entries(10).await), ["b", "a"]);
    }

    #[tokio::test]
    async fn a_cached_entry_the_file_missed_is_still_returned_with_file_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");

        let system = MonitoringSystem::open(durable_config(&path, 2)).unwrap();
        log(&system, "a").await.unwrap();
        log(&system, "b").await.unwrap();
        // Stand in for a failed write: `c` reaches the cache but not the file.
        let sink = system.audit_log.lock().unwrap().sink.take();
        log(&system, "c").await.unwrap();
        system.audit_log.lock().unwrap().sink = sink;

        assert_eq!(resource_ids(&system.get_recent_audit_entries(2).await), ["c", "b"]);
        assert_eq!(resource_ids(&system.get_recent_audit_entries(3).await), ["c", "b", "a"]);
    }

    #[tokio::test]
    async fn without_a_path_the_cap_still_drops_the_oldest() {
        let system = MonitoringSystem::new(MonitoringConfig {
            max_audit_entries: 2,
            ..MonitoringConfig::default()
        });
        for id in ["a", "b", "c"] {
            log(&system, id).await.unwrap();
        }

        assert_eq!(resource_ids(&system.get_recent_audit_entries(10).await), ["c", "b"]);
        assert_eq!(system.get_system_stats().await.audit_entries, 3);
    }

    #[test]
    fn an_unopenable_path_fails_open_and_falls_back_in_new() {
        let dir = tempfile::tempdir().unwrap();
        let config = durable_config(dir.path(), 100);

        assert!(MonitoringSystem::open(config.clone()).is_err());
        let system = MonitoringSystem::new(config);
        assert!(system.audit_log.lock().unwrap().sink.is_none());
    }

    #[tokio::test]
    async fn disabled_audit_logging_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let system = MonitoringSystem::open(MonitoringConfig {
            enable_audit_logging: false,
            ..durable_config(&path, 100)
        })
        .unwrap();

        log(&system, "a").await.unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    }

    #[tokio::test]
    async fn an_operation_tracker_reports_into_the_system_that_started_it() {
        let system = MonitoringSystem::new(MonitoringConfig::default());
        let tracker = system.start_operation("import").await;
        assert_eq!(system.get_system_stats().await.active_operations, 1);

        tracker.complete_success().await.unwrap();
        let stats = system.get_system_stats().await;
        assert_eq!(stats.active_operations, 0);
        assert_eq!(stats.successful_operations, 1);
    }
}
