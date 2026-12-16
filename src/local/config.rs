//! Configuration for `fireup local`.
//!
//! One struct, built from CLI flags, consumed by the server and the seed
//! command alike so both agree on the project, database, and storage backend.

use std::net::SocketAddr;
use std::path::PathBuf;

/// Default port for `fireup local`.
///
/// Deliberately not 8080 and not the Firebase emulator's 8080/4000 defaults, so
/// running Fireup next to other local tooling does not collide.
pub const DEFAULT_PORT: u16 = 4589;

/// A service the local process can expose.
///
/// The enum exists so `--enable` is a closed set from the start — a typo is a
/// CLI error rather than a service that silently never starts — and so the
/// discovery document grows a row, not a new shape, when a surface lands.
///
/// Variant order matters: it is the order services appear in discovery, because
/// [`LocalConfig::services`] is kept sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, clap::ValueEnum)]
pub enum Service {
    /// The `google.firestore.v1.Firestore` gRPC API.
    Firestore,
    /// The `google.datastore.v1.Datastore` gRPC API.
    Datastore,
    /// The public Identity Toolkit REST API (Firebase Auth / Identity
    /// Platform), served over HTTP/1.1 on the same port.
    Auth,
}

impl Service {
    pub const fn id(self) -> &'static str {
        match self {
            Service::Firestore => "firestore",
            Service::Datastore => "datastore",
            Service::Auth => "auth",
        }
    }

    /// Identifier of the public API surface served for this service: a
    /// fully-qualified gRPC service name, or an API host for a REST surface.
    pub const fn api(self) -> &'static str {
        match self {
            Service::Firestore => "google.firestore.v1.Firestore",
            Service::Datastore => "google.datastore.v1.Datastore",
            Service::Auth => "identitytoolkit.googleapis.com",
        }
    }

    /// Wire protocol clients use to reach this service on the shared port.
    pub const fn protocol(self) -> &'static str {
        match self {
            Service::Firestore | Service::Datastore => "grpc",
            Service::Auth => "rest",
        }
    }

    /// The documented environment variable official SDKs read to be pointed at
    /// a local endpoint instead of production.
    pub const fn client_env_var(self) -> &'static str {
        match self {
            Service::Firestore => "FIRESTORE_EMULATOR_HOST",
            Service::Datastore => "DATASTORE_EMULATOR_HOST",
            Service::Auth => "FIREBASE_AUTH_EMULATOR_HOST",
        }
    }
}

impl std::fmt::Display for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id())
    }
}

/// Everything `fireup local` needs to start.
#[derive(Debug, Clone)]
pub struct LocalConfig {
    /// Address to bind. Loopback by default — there is no auth layer.
    pub addr: SocketAddr,
    /// Project the data plane answers for, reported by discovery and used as
    /// the default when seeding.
    pub project_id: String,
    /// Database id. Firestore's default database is literally `(default)`.
    pub database_id: String,
    /// When set, documents are stored in PostgreSQL and survive a restart.
    /// When unset, storage is in-memory.
    pub postgres_url: Option<String>,
    /// Connection pool size for the PostgreSQL store.
    pub max_connections: usize,
    /// Services to enable.
    pub services: Vec<Service>,
    /// Firestore Security Rules to load for `project_id` at startup. Without
    /// it no rules are loaded and every request is served.
    pub rules_file: Option<PathBuf>,
}

impl LocalConfig {
    pub const DEFAULT_PROJECT_ID: &'static str = "fireup-local";
    pub const DEFAULT_DATABASE_ID: &'static str = "(default)";
    pub const DEFAULT_MAX_CONNECTIONS: usize = 5;

    /// Config for an in-memory server on `addr`, with every default.
    pub fn in_memory(addr: SocketAddr) -> Self {
        Self {
            addr,
            project_id: Self::DEFAULT_PROJECT_ID.to_string(),
            database_id: Self::DEFAULT_DATABASE_ID.to_string(),
            postgres_url: None,
            max_connections: Self::DEFAULT_MAX_CONNECTIONS,
            services: vec![Service::Firestore, Service::Datastore, Service::Auth],
            rules_file: None,
        }
    }

    /// Config with a single service enabled, for tests that care about one
    /// surface being absent.
    pub fn with_only(mut self, service: Service) -> Self {
        self.services = vec![service];
        self
    }

    /// Same, but storing documents in PostgreSQL.
    pub fn with_postgres(mut self, postgres_url: impl Into<String>) -> Self {
        self.postgres_url = Some(postgres_url.into());
        self
    }

    pub fn with_project_id(mut self, project_id: impl Into<String>) -> Self {
        self.project_id = project_id.into();
        self
    }

    pub fn with_database_id(mut self, database_id: impl Into<String>) -> Self {
        self.database_id = database_id.into();
        self
    }

    /// `projects/{project}/databases/{database}/documents` — the root every
    /// document name under this config hangs off.
    pub fn documents_root(&self) -> String {
        format!(
            "projects/{}/databases/{}/documents",
            self.project_id, self.database_id
        )
    }

    pub fn enables(&self, service: Service) -> bool {
        self.services.contains(&service)
    }

    /// Reject a configuration that cannot work, before anything binds a port or
    /// opens a connection.
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.project_id.trim().is_empty() {
            anyhow::bail!("--project-id must not be empty");
        }
        // The project id becomes a path segment of every document name, so a
        // slash in it would produce names that parse as something else.
        if self.project_id.contains('/') {
            anyhow::bail!("--project-id must not contain '/' (got {:?})", self.project_id);
        }
        if self.database_id.trim().is_empty() {
            anyhow::bail!("--database-id must not be empty");
        }
        if self.database_id.contains('/') {
            anyhow::bail!(
                "--database-id must not contain '/' (got {:?})",
                self.database_id
            );
        }
        if self.services.is_empty() {
            anyhow::bail!(
                "at least one service must be enabled \
                 (--enable firestore, --enable datastore, --enable auth)"
            );
        }
        if self.max_connections == 0 {
            anyhow::bail!("--max-connections must be at least 1");
        }
        // Rules govern Firestore requests; loading them into a server that
        // serves none would look like protection that is not there.
        if self.rules_file.is_some() && !self.enables(Service::Firestore) {
            anyhow::bail!("--rules-file needs the firestore service (--enable firestore)");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> LocalConfig {
        LocalConfig::in_memory("127.0.0.1:0".parse().expect("valid address"))
    }

    #[test]
    fn the_documents_root_matches_the_firestore_resource_shape() {
        let config = config().with_project_id("demo").with_database_id("(default)");
        assert_eq!(
            config.documents_root(),
            "projects/demo/databases/(default)/documents"
        );
        // And the data plane's own parser must accept it as a parent.
        crate::local::names::parse_parent_name(&config.documents_root())
            .expect("the configured root must be a valid parent");
    }

    #[test]
    fn defaults_are_in_memory_with_all_surfaces_enabled() {
        let config = config();
        assert!(config.postgres_url.is_none());
        assert!(config.enables(Service::Firestore));
        assert!(config.enables(Service::Datastore));
        assert!(config.enables(Service::Auth));
        config.validate().expect("defaults must be valid");
    }

    #[test]
    fn every_service_names_the_env_var_its_sdks_read() {
        // A service whose discovery row cannot tell a developer how to point an
        // SDK at it is not usable, so each variant has to answer all three.
        for service in [Service::Firestore, Service::Datastore, Service::Auth] {
            assert!(!service.id().is_empty());
            assert!(!service.api().is_empty());
            assert!(
                service.client_env_var().ends_with("_EMULATOR_HOST"),
                "{service}"
            );
        }
        assert_eq!(Service::Datastore.client_env_var(), "DATASTORE_EMULATOR_HOST");
        assert_eq!(Service::Auth.client_env_var(), "FIREBASE_AUTH_EMULATOR_HOST");
        assert_eq!(Service::Auth.protocol(), "rest");
        assert_eq!(Service::Firestore.protocol(), "grpc");
        assert_eq!(Service::Datastore.protocol(), "grpc");
    }

    #[test]
    fn discovery_order_is_firestore_then_datastore_then_auth() {
        let mut services = vec![Service::Auth, Service::Datastore, Service::Firestore];
        services.sort();
        assert_eq!(
            services,
            vec![Service::Firestore, Service::Datastore, Service::Auth]
        );
    }

    #[test]
    fn ids_that_would_corrupt_resource_names_are_refused() {
        for bad in ["", " ", "a/b"] {
            config()
                .with_project_id(bad)
                .validate()
                .expect_err(&format!("project id {bad:?} must be rejected"));
            config()
                .with_database_id(bad)
                .validate()
                .expect_err(&format!("database id {bad:?} must be rejected"));
        }
    }

    #[test]
    fn a_rules_file_without_firestore_is_refused() {
        let mut config = config().with_only(Service::Datastore);
        config.rules_file = Some("firestore.rules".into());
        config.validate().expect_err("rules with no Firestore to apply them to");
    }

    #[test]
    fn an_empty_service_list_is_refused() {
        let mut config = config();
        config.services.clear();
        config.validate().expect_err("a server with no services does nothing");
    }
}
