//! Symbol implementation for rjs.
//!
//! Each `JsSymbol` carries a unique numeric id and an optional description.
//! Well-known symbols (e.g. `Symbol.iterator`) reserve low ids.

use std::{
    fmt,
    sync::atomic::{AtomicU32, Ordering},
};

use crate::{GcHeader, GcObjType, GcThing};

/// First id available for user-created symbols. Ids `1..USER_SYMBOL_ID_START`
/// are reserved for well-known symbols.
pub const USER_SYMBOL_ID_START: u32 = 100;

static SYMBOL_ID: AtomicU32 = AtomicU32::new(USER_SYMBOL_ID_START);

/// A JavaScript Symbol.
#[repr(C)]
pub struct JsSymbol {
    /// GC header (must be the first field).
    pub header: GcHeader,
    /// Unique numeric id used as the property-key string suffix.
    pub id: u32,
    /// Optional human-readable description.
    pub description: Option<String>,
}

impl JsSymbol {
    /// Create a new symbol with a freshly allocated id.
    #[must_use]
    pub fn new(description: Option<String>) -> Self {
        Self {
            header: GcHeader::new(GcObjType::JsObject),
            id: SYMBOL_ID.fetch_add(1, Ordering::SeqCst),
            description,
        }
    }

    /// Create a well-known symbol with a fixed id.
    #[must_use]
    pub fn well_known(id: u32, description: &'static str) -> Self {
        Self {
            header: GcHeader::new(GcObjType::JsObject),
            id,
            description: Some(description.to_owned()),
        }
    }

    /// Property-key string used to map a symbol to an object property.
    #[must_use]
    pub fn property_key(&self) -> String {
        format!("@@symbol_{}", self.id)
    }
}

impl GcThing for JsSymbol {
    fn gc_header(&self) -> &GcHeader {
        &self.header
    }
    fn trace(&self, _visitor: &mut dyn FnMut(&GcHeader)) {}
}

impl fmt::Debug for JsSymbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Symbol({})", self.description.as_deref().unwrap_or(""))
    }
}
