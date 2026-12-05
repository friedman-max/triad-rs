//! An event block: the payload's doc, schema version and upcasters.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::aggregate::{UpcastFn, UpcastStep};

/// A payload that can be named in [`.emits`](super::CommandBuilder::emits) and folded by a
/// projection. [`events!`](crate::events) implements this for each variant payload.
pub trait Event:
    Clone + std::fmt::Debug + PartialEq + Serialize + DeserializeOwned + Send + Sync + 'static
{
    /// Serde wire name. This is the enum variant name, and the name stored in the log.
    const NAME: &'static str;
    /// Aggregate the event belongs to (`events!` sets this from the `for Aggregate` clause).
    const AGGREGATE: &'static str;
    /// First-line explanation. Empty until [`.doc`](EventBlock::doc).
    fn doc() -> &'static str {
        ""
    }
}

/// Doc, version and upcasters for one event payload.
pub struct EventBlock<E> {
    pub(crate) doc: &'static str,
    pub(crate) version: u32,
    pub(crate) upcasters: Vec<UpcastStep>,
    pub(crate) _event: std::marker::PhantomData<E>,
}

impl<E> std::fmt::Debug for EventBlock<E> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EventBlock")
            .field("doc", &self.doc)
            .field("version", &self.version)
            .finish()
    }
}

impl<E: Event> EventBlock<E> {
    /// Explanation shown in the catalog. Overrides [`Event::doc`] when set.
    #[must_use]
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }

    /// Schema version stored with new events. Payloads at an older version pass through
    /// [`upcast_from`](Self::upcast_from) before they are deserialized.
    #[must_use]
    pub fn version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    /// Rewrites a stored payload of this event at `from_version` into `from_version + 1`.
    ///
    /// `apply` receives and returns the full externally tagged JSON, the same contract as
    /// [`EventDecl::upcast_from`](crate::EventDecl::upcast_from).
    #[must_use]
    pub fn upcast_from(mut self, from_version: u32, apply: UpcastFn) -> Self {
        let to_version = from_version.saturating_add(1);
        self.upcasters.push(UpcastStep {
            from_name: E::NAME,
            from_version,
            to_version,
            apply,
        });
        self
    }

    /// Like [`upcast_from`](Self::upcast_from), for a payload that was stored under `old_name`.
    #[must_use]
    pub fn upcast_renamed_from(
        mut self,
        old_name: &'static str,
        from_version: u32,
        apply: UpcastFn,
    ) -> Self {
        let to_version = from_version.saturating_add(1);
        self.upcasters.push(UpcastStep {
            from_name: old_name,
            from_version,
            to_version,
            apply,
        });
        self
    }
}

/// Starts an event block at version 1. The doc defaults to [`Event::doc`].
pub fn event<E: Event>() -> EventBlock<E> {
    EventBlock {
        doc: E::doc(),
        version: 1,
        upcasters: Vec::new(),
        _event: std::marker::PhantomData,
    }
}

/// Erased event metadata carried by an aggregate block.
pub(crate) struct EventMeta {
    pub name: &'static str,
    pub doc: &'static str,
    pub version: u32,
    pub upcasters: Vec<UpcastStep>,
}

impl EventMeta {
    pub fn from_block<E: Event>(block: &EventBlock<E>) -> Self {
        Self {
            name: E::NAME,
            doc: block.doc,
            version: block.version,
            upcasters: block.upcasters.clone(),
        }
    }
}

/// Helper so callers can pass `json!(...)` upcasters without importing the value type here.
#[allow(dead_code)]
pub(crate) fn json_upcast(value: Value) -> Result<Value, String> {
    Ok(value)
}
