//! `match` path patterns, and matching them against document paths.
//!
//! A pattern is a list of segments, each one of:
//!
//! * a literal — `cities` — which matches that segment exactly;
//! * a single-segment wildcard — `{city}` — which matches any one segment and
//!   binds it to `city` as a string;
//! * a recursive wildcard — `{document=**}` — which matches a run of segments
//!   and binds them to `document` as a path.
//!
//! How many segments a recursive wildcard takes depends on `rules_version`, as
//! the public [rules structure](https://firebase.google.com/docs/firestore/security/rules-structure#recursive_wildcards)
//! page describes: in version 2 it matches **zero** or more, so
//! `/cities/{document=**}` covers `/cities/{city}` itself; in version 1 it
//! matches one or more and may only end a path.
//!
//! Nested `match` blocks concatenate: a block's full pattern is its parents'
//! segments followed by its own, and it applies to a document only when that
//! full pattern matches the document's whole path. A parent never applies to
//! its children's documents by being a prefix of them.

use std::fmt;

/// Which `rules_version` a ruleset declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulesVersion {
    /// No `rules_version`, or `rules_version = '1'`.
    V1,
    /// `rules_version = '2'`.
    V2,
}

impl RulesVersion {
    /// The fewest segments a recursive wildcard may match.
    const fn recursive_minimum(self) -> usize {
        match self {
            Self::V1 => 1,
            Self::V2 => 0,
        }
    }
}

/// One segment of a `match` path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Literal(String),
    /// `{name}`
    Wildcard(String),
    /// `{name=**}`
    Recursive(String),
}

impl Segment {
    /// The variable this segment binds, if any.
    pub fn variable(&self) -> Option<&str> {
        match self {
            Self::Literal(_) => None,
            Self::Wildcard(name) | Self::Recursive(name) => Some(name),
        }
    }
}

impl fmt::Display for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Literal(text) => f.write_str(text),
            Self::Wildcard(name) => write!(f, "{{{name}}}"),
            Self::Recursive(name) => write!(f, "{{{name}=**}}"),
        }
    }
}

/// The path one `match` statement names, as written — not including its
/// parents'.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathPattern {
    pub segments: Vec<Segment>,
}

impl fmt::Display for PathPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for segment in &self.segments {
            write!(f, "/{segment}")?;
        }
        Ok(())
    }
}

/// What a wildcard matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binding {
    /// A `{name}` wildcard: one segment.
    Segment(String),
    /// A `{name=**}` wildcard: the segments it covered, possibly none.
    Path(Vec<String>),
}

/// Wildcard values in the order their segments appear in the pattern.
pub type Bindings = Vec<(String, Binding)>;

/// Match `pattern` against all of `path`, returning the wildcard values on a
/// match.
///
/// When a recursive wildcard could cover different runs — only possible with
/// more than one in a pattern — the first wildcard takes as few segments as it
/// can.
pub fn match_path<S: AsRef<str>>(
    pattern: &[&Segment],
    path: &[S],
    version: RulesVersion,
) -> Option<Bindings> {
    let mut bindings = Vec::new();
    match_from(pattern, path, version, &mut bindings).then_some(bindings)
}

fn match_from<S: AsRef<str>>(
    pattern: &[&Segment],
    path: &[S],
    version: RulesVersion,
    bindings: &mut Bindings,
) -> bool {
    let Some((first, rest)) = pattern.split_first() else {
        return path.is_empty();
    };
    match first {
        Segment::Literal(text) => {
            path.first().is_some_and(|segment| segment.as_ref() == text)
                && match_from(rest, &path[1..], version, bindings)
        }
        Segment::Wildcard(name) => {
            let Some(segment) = path.first() else {
                return false;
            };
            bindings.push((name.clone(), Binding::Segment(segment.as_ref().to_string())));
            if match_from(rest, &path[1..], version, bindings) {
                return true;
            }
            bindings.pop();
            false
        }
        Segment::Recursive(name) => {
            for taken in version.recursive_minimum()..=path.len() {
                let covered = path[..taken]
                    .iter()
                    .map(|segment| segment.as_ref().to_string())
                    .collect();
                bindings.push((name.clone(), Binding::Path(covered)));
                if match_from(rest, &path[taken..], version, bindings) {
                    return true;
                }
                bindings.pop();
            }
            false
        }
    }
}

/// The path rules match against for a document of `database`: the public
/// structure docs root every Firestore rule at
/// `/databases/{database}/documents`, followed by the document's own
/// collection/document segments.
pub fn document_path<S: AsRef<str>>(database: &str, segments: &[S]) -> Vec<String> {
    ["databases", database, "documents"]
        .into_iter()
        .map(str::to_string)
        .chain(segments.iter().map(|segment| segment.as_ref().to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(text: &str) -> Segment {
        Segment::Literal(text.to_string())
    }
    fn one(name: &str) -> Segment {
        Segment::Wildcard(name.to_string())
    }
    fn all(name: &str) -> Segment {
        Segment::Recursive(name.to_string())
    }
    fn split(path: &str) -> Vec<&str> {
        path.trim_start_matches('/').split('/').collect()
    }
    fn matches(pattern: &[Segment], path: &str, version: RulesVersion) -> Option<Bindings> {
        let pattern: Vec<&Segment> = pattern.iter().collect();
        match_path(&pattern, &split(path), version)
    }

    #[test]
    fn literals_and_single_wildcards_match_exactly_one_segment_each() {
        let pattern = [lit("cities"), one("city")];
        assert_eq!(
            matches(&pattern, "/cities/SF", RulesVersion::V2),
            Some(vec![("city".into(), Binding::Segment("SF".into()))])
        );
        assert_eq!(matches(&pattern, "/cities", RulesVersion::V2), None);
        assert_eq!(matches(&pattern, "/towns/SF", RulesVersion::V2), None);
        // A parent pattern does not match its children's documents.
        assert_eq!(
            matches(&pattern, "/cities/SF/landmarks/bridge", RulesVersion::V2),
            None
        );
    }

    #[test]
    fn a_v2_recursive_wildcard_matches_zero_or_more_segments() {
        // The docs' example: `/cities/{document=**}` covers documents in
        // `cities` and in its subcollections.
        let pattern = [lit("cities"), all("document")];
        for (path, covered) in [
            ("/cities/SF", vec!["SF"]),
            (
                "/cities/SF/landmarks/bridge",
                vec!["SF", "landmarks", "bridge"],
            ),
        ] {
            assert_eq!(
                matches(&pattern, path, RulesVersion::V2),
                Some(vec![(
                    "document".into(),
                    Binding::Path(covered.into_iter().map(String::from).collect())
                )]),
                "{path}"
            );
        }
        // Zero segments: the wildcard can cover nothing at all.
        assert_eq!(
            matches(&pattern, "/cities", RulesVersion::V2),
            Some(vec![("document".into(), Binding::Path(vec![]))])
        );
    }

    #[test]
    fn a_v1_recursive_wildcard_needs_at_least_one_segment() {
        let pattern = [lit("cities"), all("document")];
        assert_eq!(matches(&pattern, "/cities", RulesVersion::V1), None);
        assert!(matches(&pattern, "/cities/SF", RulesVersion::V1).is_some());
        assert!(matches(&pattern, "/cities/SF/landmarks/x", RulesVersion::V1).is_some());
    }

    #[test]
    fn a_leading_recursive_wildcard_matches_a_collection_anywhere() {
        // The collection-group form: `/{path=**}/posts/{post}`.
        let pattern = [all("path"), lit("posts"), one("post")];
        let bound = matches(&pattern, "/users/alice/posts/p1", RulesVersion::V2)
            .expect("a nested posts document");
        assert_eq!(
            bound,
            vec![
                (
                    "path".into(),
                    Binding::Path(vec!["users".into(), "alice".into()])
                ),
                ("post".into(), Binding::Segment("p1".into())),
            ]
        );
        assert!(matches(&pattern, "/posts/p1", RulesVersion::V2).is_some());
        assert!(matches(&pattern, "/users/alice/comments/c1", RulesVersion::V2).is_none());
    }

    #[test]
    fn the_rules_path_of_a_document_is_rooted_at_its_database() {
        assert_eq!(
            document_path("(default)", &["users", "alice"]),
            ["databases", "(default)", "documents", "users", "alice"]
        );
    }

    #[test]
    fn a_pattern_prints_as_written() {
        let pattern = PathPattern {
            segments: vec![lit("cities"), one("city"), all("rest")],
        };
        assert_eq!(pattern.to_string(), "/cities/{city}/{rest=**}");
    }
}
