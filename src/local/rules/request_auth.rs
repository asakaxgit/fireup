//! Who is calling: the caller a gRPC request's metadata names.
//!
//! Security Rules decide on `request.auth`, which is built from the ID token a
//! client SDK sends as `authorization: Bearer <token>`. Three callers are told
//! apart:
//!
//! * **no credential** — `request.auth` is `null`;
//! * **`Bearer owner`** — the credential Google's open-source server client
//!   libraries send when pointed at a local endpoint with
//!   `FIRESTORE_EMULATOR_HOST`. Server client libraries bypass Security Rules
//!   (documented in "Get started with Cloud Firestore Security Rules"), so this
//!   caller is privileged;
//! * **`Bearer <ID token>`** — an end user. The token is unsigned, as every
//!   token a local endpoint deals in is (see [`crate::local::auth::token`]),
//!   but its project, subject and expiry are still checked.
//!
//! Nothing here decides access; it only reads the caller. A credential that
//! cannot be read is an error rather than "no credential", so that the
//! evaluator can refuse it instead of quietly treating a broken token as
//! signed-out.

use serde_json::{Map, Value as Json};
use tonic::metadata::MetadataMap;

use crate::local::auth::token::{read_id_token, TokenError};

/// The bearer value that marks a privileged server client.
pub const OWNER_TOKEN: &str = "owner";

/// The caller of one request.
#[derive(Debug, Clone, PartialEq)]
pub enum RequestAuth {
    /// No `authorization` header: `request.auth == null`.
    Unauthenticated,
    /// A server client library (`Bearer owner`). Not subject to rules.
    Privileged,
    /// An end user with a valid ID token.
    User(UserAuth),
}

/// An end user, as `request.auth` exposes them.
#[derive(Debug, Clone, PartialEq)]
pub struct UserAuth {
    /// `request.auth.uid` — the token's `sub` (or `user_id`).
    pub uid: String,
    /// `request.auth.token` — the whole claim set, custom claims included.
    pub token: Map<String, Json>,
}

/// Why the credential on a request could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialError {
    /// More than one `authorization` value, or one that is not text.
    Unreadable,
    /// An `authorization` value that is not `Bearer <token>`.
    NotBearer,
    /// A bearer token that is not a usable ID token for this project.
    Token(TokenError),
}

impl CredentialError {
    /// A sentence for a status message.
    pub fn message(self) -> &'static str {
        match self {
            CredentialError::Unreadable => "the authorization header could not be read",
            CredentialError::NotBearer => "the authorization header is not a Bearer credential",
            CredentialError::Token(TokenError::Expired) => "the ID token has expired",
            CredentialError::Token(TokenError::WrongAudience) => {
                "the ID token was issued for a different project"
            }
            CredentialError::Token(TokenError::MissingSubject) => "the ID token has no subject",
            CredentialError::Token(TokenError::Malformed) => "the ID token is malformed",
        }
    }
}

impl std::fmt::Display for CredentialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for CredentialError {}

impl RequestAuth {
    /// Read the caller from `metadata`, checking an ID token against
    /// `project_id` — the project the request addresses — at `now_seconds`.
    pub fn from_metadata(
        metadata: &MetadataMap,
        project_id: &str,
        now_seconds: i64,
    ) -> Result<Self, CredentialError> {
        let mut values = metadata.get_all("authorization").iter();
        let Some(value) = values.next() else {
            return Ok(RequestAuth::Unauthenticated);
        };
        // Two credentials on one request is not something to pick between.
        if values.next().is_some() {
            return Err(CredentialError::Unreadable);
        }
        let value = value.to_str().map_err(|_| CredentialError::Unreadable)?;
        Self::from_authorization(value, project_id, now_seconds)
    }

    /// Read the caller from one `authorization` value.
    pub fn from_authorization(
        value: &str,
        project_id: &str,
        now_seconds: i64,
    ) -> Result<Self, CredentialError> {
        let (scheme, token) = value
            .trim()
            .split_once(' ')
            .ok_or(CredentialError::NotBearer)?;
        // The scheme is case-insensitive (RFC 9110 §11.1).
        if !scheme.eq_ignore_ascii_case("bearer") {
            return Err(CredentialError::NotBearer);
        }
        let token = token.trim();
        if token.is_empty() {
            return Err(CredentialError::NotBearer);
        }
        if token == OWNER_TOKEN {
            return Ok(RequestAuth::Privileged);
        }

        let (checked, claims) =
            read_id_token(token, project_id, now_seconds).map_err(CredentialError::Token)?;
        Ok(RequestAuth::User(UserAuth {
            uid: checked.local_id,
            token: claims,
        }))
    }

    /// Whether this caller bypasses Security Rules.
    pub fn is_privileged(&self) -> bool {
        matches!(self, RequestAuth::Privileged)
    }

    /// The signed-in user, if there is one.
    pub fn user(&self) -> Option<&UserAuth> {
        match self {
            RequestAuth::User(user) => Some(user),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::auth::base64url_encode;
    use serde_json::json;

    const NOW: i64 = 1_700_000_000;

    /// An unsigned JWT with the claim set `@firebase/rules-unit-testing`'s
    /// `authenticatedContext` produces for a mock user.
    fn mock_user_token(claims: Json) -> String {
        let header = json!({ "alg": "none", "typ": "JWT" });
        format!(
            "{}.{}.",
            base64url_encode(header.to_string().as_bytes()),
            base64url_encode(claims.to_string().as_bytes())
        )
    }

    fn alice(project: &str) -> String {
        mock_user_token(json!({
            "iss": format!("https://securetoken.google.com/{project}"),
            "aud": project,
            "iat": NOW,
            "exp": NOW + 3600,
            "auth_time": NOW,
            "sub": "alice",
            "user_id": "alice",
            "email": "alice@example.com",
            "admin": true,
            "firebase": { "sign_in_provider": "custom", "identities": {} },
        }))
    }

    fn metadata(values: &[&str]) -> MetadataMap {
        let mut metadata = MetadataMap::new();
        for value in values {
            metadata.append("authorization", value.parse().expect("ascii metadata"));
        }
        metadata
    }

    #[test]
    fn no_header_is_an_unauthenticated_caller() {
        assert_eq!(
            RequestAuth::from_metadata(&MetadataMap::new(), "demo", NOW),
            Ok(RequestAuth::Unauthenticated)
        );
    }

    #[test]
    fn bearer_owner_is_privileged() {
        for value in ["Bearer owner", "bearer owner", "  Bearer   owner  "] {
            let auth = RequestAuth::from_metadata(&metadata(&[value]), "demo", NOW)
                .unwrap_or_else(|error| panic!("{value:?}: {error}"));
            assert!(auth.is_privileged(), "{value:?}");
            assert!(auth.user().is_none());
        }
    }

    #[test]
    fn an_id_token_becomes_the_user_with_every_claim() {
        let header = format!("Bearer {}", alice("demo"));
        let auth = RequestAuth::from_metadata(&metadata(&[&header]), "demo", NOW).expect("user");

        let user = auth.user().expect("a user");
        assert_eq!(user.uid, "alice");
        assert_eq!(user.token["email"], "alice@example.com");
        assert_eq!(
            user.token["admin"], true,
            "custom claims reach request.auth.token"
        );
        assert_eq!(user.token["firebase"]["sign_in_provider"], "custom");
        assert!(!auth.is_privileged());
    }

    #[test]
    fn a_token_for_another_project_or_past_its_expiry_is_refused() {
        let header = format!("Bearer {}", alice("demo"));
        assert_eq!(
            RequestAuth::from_metadata(&metadata(&[&header]), "other", NOW),
            Err(CredentialError::Token(TokenError::WrongAudience))
        );
        assert_eq!(
            RequestAuth::from_metadata(&metadata(&[&header]), "demo", NOW + 3600),
            Err(CredentialError::Token(TokenError::Expired))
        );
    }

    #[test]
    fn unreadable_credentials_are_errors_not_signed_out() {
        let no_subject = format!(
            "Bearer {}",
            mock_user_token(json!({ "aud": "demo", "exp": NOW + 60 }))
        );
        for (values, expected) in [
            (vec!["Basic dXNlcjpwYXNz"], CredentialError::NotBearer),
            (vec!["Bearer"], CredentialError::NotBearer),
            (vec!["Bearer   "], CredentialError::NotBearer),
            (vec!["owner"], CredentialError::NotBearer),
            (
                vec!["Bearer not-a-jwt"],
                CredentialError::Token(TokenError::Malformed),
            ),
            (
                vec![no_subject.as_str()],
                CredentialError::Token(TokenError::MissingSubject),
            ),
            (
                vec!["Bearer owner", "Bearer owner"],
                CredentialError::Unreadable,
            ),
        ] {
            assert_eq!(
                RequestAuth::from_metadata(&metadata(&values), "demo", NOW),
                Err(expected),
                "{values:?}"
            );
            assert!(!expected.message().is_empty());
        }
    }
}
