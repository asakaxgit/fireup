//! Rule methods, and which one each Firestore RPC is checked with.
//!
//! The public [rules structure](https://firebase.google.com/docs/firestore/security/rules-structure#granular_operations)
//! page splits `read` into `get` and `list`, and `write` into `create`,
//! `update` and `delete`; a request is always one of those five. Which RPC
//! makes which request comes from the vendored `google/firestore/v1` protos
//! and the public [rules and queries](https://firebase.google.com/docs/firestore/security/rules-query)
//! page, which says a query is checked with `list`.

use std::fmt;

/// What a single request does to a document: one of the five granular
/// methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    List,
    Create,
    Update,
    Delete,
}

impl Method {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::List => "list",
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A method an `allow` statement names: a granular one or one of the two
/// shorthands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AllowMethod {
    Get,
    List,
    /// `get` and `list`.
    Read,
    Create,
    Update,
    Delete,
    /// `create`, `update` and `delete`.
    Write,
}

impl AllowMethod {
    /// Every name an `allow` statement accepts, in the order the docs list
    /// them.
    pub const NAMES: [&'static str; 7] =
        ["get", "list", "read", "create", "update", "delete", "write"];

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "get" => Self::Get,
            "list" => Self::List,
            "read" => Self::Read,
            "create" => Self::Create,
            "update" => Self::Update,
            "delete" => Self::Delete,
            "write" => Self::Write,
            _ => return None,
        })
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::List => "list",
            Self::Read => "read",
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
            Self::Write => "write",
        }
    }

    /// Whether this names `method`.
    pub const fn covers(self, method: Method) -> bool {
        matches!(
            (self, method),
            (Self::Get | Self::Read, Method::Get)
                | (Self::List | Self::Read, Method::List)
                | (Self::Create | Self::Write, Method::Create)
                | (Self::Update | Self::Write, Method::Update)
                | (Self::Delete | Self::Write, Method::Delete)
        )
    }
}

impl fmt::Display for AllowMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The RPCs of `google.firestore.v1.Firestore`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rpc {
    GetDocument,
    ListDocuments,
    UpdateDocument,
    DeleteDocument,
    BatchGetDocuments,
    BeginTransaction,
    Commit,
    Rollback,
    RunQuery,
    ExecutePipeline,
    RunAggregationQuery,
    PartitionQuery,
    Write,
    Listen,
    ListCollectionIds,
    BatchWrite,
    CreateDocument,
}

/// How a request on an RPC is checked against rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Every document the request names, or the query it runs, is checked
    /// with this method.
    Checked(Method),
    /// Each write is checked on its own, with [`write_method`]; the request
    /// succeeds only if every write is allowed.
    EachWrite,
    /// Each listen target is checked on its own: a documents target with
    /// `get` per document, a query target with `list`.
    EachTarget,
    /// The request reads and writes no document, so no rule applies.
    NoDocument,
    /// No public source names a rule method for this RPC. Fail closed: an
    /// end user's request is refused; a privileged caller still bypasses
    /// rules.
    Unmapped,
}

impl Rpc {
    pub const fn access(self) -> Access {
        match self {
            Self::GetDocument | Self::BatchGetDocuments => Access::Checked(Method::Get),
            Self::ListDocuments | Self::RunQuery | Self::RunAggregationQuery => {
                Access::Checked(Method::List)
            }
            Self::CreateDocument => Access::Checked(Method::Create),
            Self::DeleteDocument => Access::Checked(Method::Delete),
            // An `UpdateDocument` without an `exists` precondition is an
            // upsert, so like a `Commit` write it is a create or an update
            // depending on whether the document is there.
            Self::UpdateDocument | Self::Commit | Self::BatchWrite | Self::Write => {
                Access::EachWrite
            }
            Self::Listen => Access::EachTarget,
            Self::BeginTransaction | Self::Rollback => Access::NoDocument,
            Self::ListCollectionIds | Self::PartitionQuery | Self::ExecutePipeline => {
                Access::Unmapped
            }
        }
    }
}

/// What one write does, as far as choosing a rule method goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteKind {
    /// `Write.update` or a transform-only write: it leaves a document behind.
    Set,
    /// `Write.delete`.
    Delete,
}

/// The method one write is checked with. The docs define `create` as a write
/// to a document that does not exist and `update` as a write to one that does.
pub const fn write_method(kind: WriteKind, document_exists: bool) -> Method {
    match (kind, document_exists) {
        (WriteKind::Delete, _) => Method::Delete,
        (WriteKind::Set, false) => Method::Create,
        (WriteKind::Set, true) => Method::Update,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRANULAR: [Method; 5] = [
        Method::Get,
        Method::List,
        Method::Create,
        Method::Update,
        Method::Delete,
    ];

    fn covered(allow: AllowMethod) -> Vec<Method> {
        GRANULAR
            .into_iter()
            .filter(|method| allow.covers(*method))
            .collect()
    }

    #[test]
    fn read_and_write_are_shorthands_for_the_granular_methods() {
        assert_eq!(covered(AllowMethod::Read), [Method::Get, Method::List]);
        assert_eq!(
            covered(AllowMethod::Write),
            [Method::Create, Method::Update, Method::Delete]
        );
        for (allow, method) in [
            (AllowMethod::Get, Method::Get),
            (AllowMethod::List, Method::List),
            (AllowMethod::Create, Method::Create),
            (AllowMethod::Update, Method::Update),
            (AllowMethod::Delete, Method::Delete),
        ] {
            assert_eq!(covered(allow), [method], "{allow}");
        }
    }

    #[test]
    fn every_allow_name_round_trips() {
        for name in AllowMethod::NAMES {
            assert_eq!(
                AllowMethod::from_name(name).map(AllowMethod::name),
                Some(name)
            );
        }
        assert_eq!(AllowMethod::from_name("reed"), None);
        assert_eq!(AllowMethod::from_name("READ"), None);
    }

    #[test]
    fn rpcs_map_to_the_documented_methods() {
        for (rpc, access) in [
            (Rpc::GetDocument, Access::Checked(Method::Get)),
            (Rpc::BatchGetDocuments, Access::Checked(Method::Get)),
            (Rpc::RunQuery, Access::Checked(Method::List)),
            (Rpc::RunAggregationQuery, Access::Checked(Method::List)),
            (Rpc::ListDocuments, Access::Checked(Method::List)),
            (Rpc::CreateDocument, Access::Checked(Method::Create)),
            (Rpc::DeleteDocument, Access::Checked(Method::Delete)),
            (Rpc::UpdateDocument, Access::EachWrite),
            (Rpc::Commit, Access::EachWrite),
            (Rpc::BatchWrite, Access::EachWrite),
            (Rpc::Write, Access::EachWrite),
            (Rpc::Listen, Access::EachTarget),
            (Rpc::BeginTransaction, Access::NoDocument),
            (Rpc::Rollback, Access::NoDocument),
            (Rpc::ListCollectionIds, Access::Unmapped),
            (Rpc::PartitionQuery, Access::Unmapped),
            (Rpc::ExecutePipeline, Access::Unmapped),
        ] {
            assert_eq!(rpc.access(), access, "{rpc:?}");
        }
    }

    #[test]
    fn a_write_is_a_create_an_update_or_a_delete() {
        assert_eq!(write_method(WriteKind::Set, false), Method::Create);
        assert_eq!(write_method(WriteKind::Set, true), Method::Update);
        assert_eq!(write_method(WriteKind::Delete, true), Method::Delete);
        assert_eq!(write_method(WriteKind::Delete, false), Method::Delete);
    }
}
