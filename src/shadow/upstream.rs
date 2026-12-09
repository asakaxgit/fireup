//! How the proxy reaches its two backends, and the credentials it gives the
//! primary.
//!
//! A backend is either `host:port`, dialled in plaintext the way emulators and
//! `fireup local` expect, or `https://host[:port]`, dialled over TLS checked
//! against the system's root certificates. The second is how the primary can be
//! production Firestore (`https://firestore.googleapis.com`).
//!
//! An SDK pointed at the proxy is in emulator mode, so the `authorization` it
//! sends is not a real credential and production rejects it. With a token
//! command, the proxy sets the primary's `authorization` itself. Only the
//! primary's copy of each request carries that token; the shadow gets the
//! client's metadata as it arrived.

use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use tokio::sync::Mutex;
use tonic::metadata::{Ascii, MetadataMap, MetadataValue};
use tonic::transport::{Channel, ClientTlsConfig};
use tonic::Status;
use tracing::{debug, warn};

/// How long one token from the token command is used before the command runs
/// again. Google access tokens live an hour, and `gcloud` hands out a cached
/// one until close to its expiry, so asking every few minutes keeps the token
/// fresh without running the command on every call.
pub const TOKEN_REFRESH: Duration = Duration::from_secs(5 * 60);

/// A backend address as given on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upstream {
    /// `host:port` (or `http://host:port`), plaintext.
    Plaintext(String),
    /// `https://host[:port]`, TLS against the system's root certificates.
    Tls(String),
}

impl Upstream {
    pub fn parse(address: &str) -> Result<Self> {
        if let Some(rest) = address.strip_prefix("https://") {
            let authority = rest.trim_end_matches('/');
            if authority.is_empty() || authority.contains('/') {
                bail!("{address:?} is not https://host[:port]");
            }
            return Ok(Self::Tls(authority.to_string()));
        }
        let authority = address.strip_prefix("http://").unwrap_or(address);
        let authority = authority.trim_end_matches('/');
        if authority.is_empty() || authority.contains("://") || authority.contains('/') {
            bail!("{address:?} is not host:port or https://host[:port]");
        }
        Ok(Self::Plaintext(authority.to_string()))
    }

    /// Where plaintext connections the proxy does not mirror (HTTP/1.1) can be
    /// relayed byte for byte. A TLS upstream has nowhere: relaying would mean
    /// handing the client's plaintext to a TLS port.
    pub fn relay_target(&self) -> Option<&str> {
        match self {
            Self::Plaintext(authority) => Some(authority),
            Self::Tls(_) => None,
        }
    }

    pub fn is_tls(&self) -> bool {
        matches!(self, Self::Tls(_))
    }

    /// A lazy channel, so the proxy starts even while an upstream is still
    /// coming up: a primary that is down fails the client's call, a shadow that
    /// is down is a divergence, and neither is a reason to refuse to listen.
    pub fn channel(&self) -> Result<Channel> {
        let channel = match self {
            Self::Plaintext(authority) => Channel::from_shared(format!("http://{authority}"))
                .with_context(|| format!("{authority:?} is not a host:port address"))?,
            Self::Tls(authority) => Channel::from_shared(format!("https://{authority}"))
                .with_context(|| format!("{authority:?} is not a host[:port] address"))?
                .tls_config(ClientTlsConfig::new().with_native_roots())
                .context("failed to set up TLS")?,
        };
        Ok(channel.connect_lazy())
    }
}

impl std::fmt::Display for Upstream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plaintext(authority) => f.write_str(authority),
            Self::Tls(authority) => write!(f, "https://{authority}"),
        }
    }
}

/// The metadata the proxy sets on the primary's copy of every call.
#[derive(Default)]
pub(crate) struct PrimaryCredentials {
    /// Shell command that prints an OAuth access token.
    token_command: Option<String>,
    /// Sent as `x-goog-user-project`: the project that user credentials bill
    /// quota to.
    quota_project: Option<MetadataValue<Ascii>>,
    /// The last token and when it was fetched. A mutex rather than a lock-free
    /// cell so that concurrent calls wait for one refresh instead of each
    /// running the command.
    cached: Mutex<Option<(Instant, MetadataValue<Ascii>)>>,
}

impl PrimaryCredentials {
    pub(crate) fn new(
        token_command: Option<String>,
        quota_project: Option<String>,
    ) -> Result<Self> {
        let quota_project = quota_project
            .map(|project| {
                MetadataValue::try_from(project.as_str())
                    .with_context(|| format!("{project:?} is not a valid quota project"))
            })
            .transpose()?;
        Ok(Self {
            token_command,
            quota_project,
            cached: Mutex::new(None),
        })
    }

    /// Set this proxy's credentials on the primary's copy of a request. The
    /// client's own `authorization` is replaced, not kept alongside.
    pub(crate) async fn apply(&self, metadata: &mut MetadataMap) -> Result<(), Status> {
        if let Some(command) = &self.token_command {
            let token = self.token(command).await?;
            metadata.insert("authorization", token);
        }
        if let Some(project) = &self.quota_project {
            metadata.insert("x-goog-user-project", project.clone());
        }
        Ok(())
    }

    async fn token(&self, command: &str) -> Result<MetadataValue<Ascii>, Status> {
        let mut cached = self.cached.lock().await;
        if let Some((fetched, token)) = cached.as_ref() {
            if fetched.elapsed() < TOKEN_REFRESH {
                return Ok(token.clone());
            }
        }

        let token = run_token_command(command).await.map_err(|error| {
            // The detail goes to the proxy's log, not to the client: it can
            // carry the command's stderr.
            warn!("--primary-token-command failed: {error:#}");
            Status::unavailable(
                "fireup shadow could not get an access token for the primary; see the proxy log",
            )
        })?;
        debug!("refreshed the primary's access token");
        *cached = Some((Instant::now(), token.clone()));
        Ok(token)
    }
}

/// Run `command` through the platform shell and turn what it prints into a
/// sensitive `Bearer` header value.
async fn run_token_command(command: &str) -> Result<MetadataValue<Ascii>> {
    let mut shell = if cfg!(windows) {
        let mut shell = tokio::process::Command::new("cmd");
        shell.arg("/C");
        shell
    } else {
        let mut shell = tokio::process::Command::new("sh");
        shell.arg("-c");
        shell
    };
    let output = shell
        .arg(command)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .with_context(|| format!("could not run {command:?}"))?;
    if !output.status.success() {
        bail!(
            "{command:?} exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    let stdout = String::from_utf8(output.stdout).context("the token is not UTF-8")?;
    let token = stdout.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        bail!("{command:?} must print exactly one access token");
    }
    let mut value = MetadataValue::try_from(format!("Bearer {token}"))
        .context("the token is not a valid header value")?;
    // Keeps it out of the HPACK dynamic table and out of `Debug` output.
    value.set_sensitive(true);
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_and_tls_addresses_parse() {
        assert_eq!(
            Upstream::parse("127.0.0.1:8080").unwrap(),
            Upstream::Plaintext("127.0.0.1:8080".into())
        );
        assert_eq!(
            Upstream::parse("http://localhost:4589/").unwrap(),
            Upstream::Plaintext("localhost:4589".into())
        );
        let production = Upstream::parse("https://firestore.googleapis.com").unwrap();
        assert_eq!(production, Upstream::Tls("firestore.googleapis.com".into()));
        assert_eq!(production.relay_target(), None);
        assert_eq!(production.to_string(), "https://firestore.googleapis.com");

        for bad in [
            "",
            "https://",
            "grpc://x:1",
            "https://host/path",
            "host:1/path",
        ] {
            assert!(Upstream::parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[tokio::test]
    async fn tls_channel_builds_with_system_roots() {
        Upstream::parse("https://firestore.googleapis.com")
            .unwrap()
            .channel()
            .expect("a TLS channel");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn token_replaces_the_clients_authorization() {
        let credentials =
            PrimaryCredentials::new(Some("printf ' tok-1\\n'".into()), Some("my-project".into()))
                .unwrap();
        let mut metadata = MetadataMap::new();
        metadata.insert("authorization", "Bearer owner".parse().unwrap());

        credentials.apply(&mut metadata).await.unwrap();

        let authorization: Vec<_> = metadata.get_all("authorization").iter().collect();
        assert_eq!(authorization, ["Bearer tok-1"]);
        assert!(authorization[0].is_sensitive());
        assert_eq!(metadata.get("x-goog-user-project").unwrap(), "my-project");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn token_is_cached_between_calls() {
        let dir = tempfile::tempdir().unwrap();
        let counter = dir.path().join("runs");
        let command = format!("echo run >> '{}'; echo tok", counter.display());
        let credentials = PrimaryCredentials::new(Some(command), None).unwrap();

        for _ in 0..3 {
            credentials.apply(&mut MetadataMap::new()).await.unwrap();
        }

        let runs = std::fs::read_to_string(counter).unwrap();
        assert_eq!(runs.lines().count(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failing_or_empty_command_is_unavailable() {
        for command in ["echo secret-detail >&2; exit 3", "true", "echo two tokens"] {
            let credentials = PrimaryCredentials::new(Some(command.into()), None).unwrap();
            let status = credentials
                .apply(&mut MetadataMap::new())
                .await
                .expect_err(command);
            assert_eq!(status.code(), tonic::Code::Unavailable, "{command}");
            assert!(!status.message().contains("secret-detail"));
        }
    }

    #[tokio::test]
    async fn without_a_command_the_clients_authorization_is_kept() {
        let credentials = PrimaryCredentials::new(None, None).unwrap();
        let mut metadata = MetadataMap::new();
        metadata.insert("authorization", "Bearer owner".parse().unwrap());
        credentials.apply(&mut metadata).await.unwrap();
        assert_eq!(metadata.get("authorization").unwrap(), "Bearer owner");
    }
}
