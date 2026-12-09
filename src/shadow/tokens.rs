//! Pairing the opaque values two backends mint for the same thing.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

/// How many pairings one [`Correspondence`] keeps before it forgets the oldest.
///
/// Transactions, page tokens, and cursors are short-lived: a client hands one
/// back within moments of receiving it. The cap only stops a long proxy run
/// from growing without bound.
pub const RETAINED_PAIRS: usize = 10_000;

/// Which shadow value stands for which primary value.
///
/// Transaction ids, page tokens, and cursors are opaque, so the primary and the
/// shadow each mint their own for the same transaction or page. The client only
/// ever sees the primary's, so every value it sends back has to be swapped for
/// the shadow's before the shadow sees it.
#[derive(Debug, Default)]
pub struct Correspondence {
    inner: Mutex<Pairs>,
}

#[derive(Debug, Default)]
struct Pairs {
    shadow_for: HashMap<Vec<u8>, Vec<u8>>,
    /// Primary values in the order they were learned, oldest first.
    order: VecDeque<Vec<u8>>,
}

impl Correspondence {
    /// Remember that `shadow` stands for `primary`.
    ///
    /// Ignored unless both are present: if only one side minted a value, there
    /// is nothing to pair, and that disagreement is reported by the comparison.
    pub fn learn(&self, primary: &[u8], shadow: &[u8]) {
        if primary.is_empty() || shadow.is_empty() {
            return;
        }
        let mut pairs = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if pairs
            .shadow_for
            .insert(primary.to_vec(), shadow.to_vec())
            .is_none()
        {
            pairs.order.push_back(primary.to_vec());
        }
        while pairs.order.len() > RETAINED_PAIRS {
            if let Some(oldest) = pairs.order.pop_front() {
                pairs.shadow_for.remove(&oldest);
            }
        }
    }

    /// Swap a primary value for the shadow's.
    ///
    /// An unknown value is left alone. The shadow then sees an id it never
    /// issued and answers with an error, which the comparison reports — a
    /// better outcome than guessing.
    pub fn translate(&self, value: &mut Vec<u8>) {
        if value.is_empty() {
            return;
        }
        let pairs = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(shadow) = pairs.shadow_for.get(value.as_slice()) {
            value.clone_from(shadow);
        }
    }

    /// [`Correspondence::translate`] for values carried as strings, such as
    /// page tokens.
    pub fn translate_str(&self, value: &mut String) {
        let mut bytes = std::mem::take(value).into_bytes();
        self.translate(&mut bytes);
        // Learned from strings, so the shadow's value is UTF-8 too.
        *value = String::from_utf8(bytes).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_learned_value_is_swapped_and_an_unknown_one_is_left_alone() {
        let pairs = Correspondence::default();
        pairs.learn(b"primary-txn", b"shadow-txn");

        let mut known = b"primary-txn".to_vec();
        pairs.translate(&mut known);
        assert_eq!(known, b"shadow-txn");

        let mut unknown = b"never-seen".to_vec();
        pairs.translate(&mut unknown);
        assert_eq!(unknown, b"never-seen");
    }

    #[test]
    fn a_value_only_one_side_minted_is_not_paired() {
        let pairs = Correspondence::default();
        pairs.learn(b"primary-only", b"");
        pairs.learn(b"", b"shadow-only");

        let mut value = b"primary-only".to_vec();
        pairs.translate(&mut value);
        assert_eq!(value, b"primary-only");
    }

    #[test]
    fn string_tokens_translate_too() {
        let pairs = Correspondence::default();
        pairs.learn(b"page-2-primary", b"page-2-shadow");

        let mut token = "page-2-primary".to_string();
        pairs.translate_str(&mut token);
        assert_eq!(token, "page-2-shadow");
    }

    #[test]
    fn the_oldest_pairing_is_forgotten_past_the_cap() {
        let pairs = Correspondence::default();
        for n in 0..=RETAINED_PAIRS {
            pairs.learn(format!("p{n}").as_bytes(), format!("s{n}").as_bytes());
        }

        let mut oldest = b"p0".to_vec();
        pairs.translate(&mut oldest);
        assert_eq!(oldest, b"p0", "the first pairing is past the cap");

        let mut newest = format!("p{RETAINED_PAIRS}").into_bytes();
        pairs.translate(&mut newest);
        assert_eq!(newest, format!("s{RETAINED_PAIRS}").into_bytes());
    }
}
