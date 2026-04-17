//! JavaScript object model with shape-based (hidden class) property storage.
//!
//! Objects in rjs use a shape-based system inspired by V8's hidden classes and
//! QuickJS's approach. Each object references a [`Shape`] that describes the
//! layout of its properties. Shapes are immutable and shared across objects
//! with the same property structure, enabling efficient property lookups.
//!
//! ## Property Storage
//!
//! Properties are stored in a flat `Vec<Property>` on the object, with the
//! shape providing name-to-index mapping via a hash table. Property flags
//! (configurable, enumerable, writable, getter/setter) follow the ECMAScript
//! specification.

use std::{collections::HashMap, fmt};

use indexmap::IndexMap;

use crate::{
    atom::Atom,
    gc::{GcHeader, GcObjType, GcThing},
    value::JsValue,
};

/// Flags describing a property's attributes per the ECMAScript specification.
///
/// These correspond to the `[[Configurable]]`, `[[Enumerable]]`, `[[Writable]]`
/// attributes and the getter/setter indicator.
///
/// # Examples
///
/// ```
/// use rjs_core::PropertyFlags;
///
/// let flags = PropertyFlags::CONFIGURABLE | PropertyFlags::ENUMERABLE | PropertyFlags::WRITABLE;
/// assert!(flags.contains(PropertyFlags::WRITABLE));
/// assert!(!flags.contains(PropertyFlags::GETSET));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyFlags(u8);

impl PropertyFlags {
    /// The property can be deleted and its attributes changed.
    pub const CONFIGURABLE: Self = Self(1);
    /// The property appears in `for...in` loops and `Object.keys()`.
    pub const ENUMERABLE: Self = Self(2);
    /// The property value can be changed (data properties only).
    pub const WRITABLE: Self = Self(4);
    /// The property is an accessor (getter/setter) rather than a data property.
    pub const GETSET: Self = Self(8);

    /// Default flags for a data property: configurable, enumerable, writable.
    pub const DEFAULT_DATA: Self = Self(1 | 2 | 4);

    /// No flags set.
    pub const EMPTY: Self = Self(0);

    /// Create flags from a raw byte.
    #[inline]
    pub const fn from_raw(bits: u8) -> Self {
        Self(bits)
    }

    /// Get the raw byte value.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Check if all bits in `other` are set in `self`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::PropertyFlags;
    ///
    /// let flags = PropertyFlags::CONFIGURABLE | PropertyFlags::WRITABLE;
    /// assert!(flags.contains(PropertyFlags::CONFIGURABLE));
    /// assert!(!flags.contains(PropertyFlags::ENUMERABLE));
    /// ```
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }
}

impl std::ops::BitOr for PropertyFlags {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitAnd for PropertyFlags {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl std::ops::BitOrAssign for PropertyFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// A property descriptor within a [`Shape`].
///
/// Describes the name (atom), flags, and hash chain linkage for a single
/// property slot.
#[derive(Debug, Clone)]
pub struct ShapeProperty {
    /// The interned property name.
    pub atom: Atom,
    /// Property attribute flags.
    pub flags: PropertyFlags,
    /// Next index in the property hash chain (u32::MAX = end of chain).
    pub hash_next: u32,
}

/// Sentinel value indicating end of a hash chain.
const HASH_CHAIN_END: u32 = u32::MAX;

/// An object shape (hidden class) describing property layout.
///
/// Shapes are immutable once created. When a property is added to an object,
/// a new shape is created (or an existing transition is reused). Multiple
/// objects with the same property structure share the same shape.
pub struct Shape {
    header: GcHeader,
    proto: Option<JsValue>,
    properties: Vec<ShapeProperty>,
    prop_hash: Vec<u32>,
    hash_size: u32,
    deleted_count: u32,
}

impl Shape {
    /// Create a new empty shape with an optional prototype.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::Shape;
    ///
    /// let shape = Shape::new(None);
    /// assert_eq!(shape.property_count(), 0);
    /// ```
    pub fn new(proto: Option<JsValue>) -> Self {
        let hash_size = 4u32;
        Self {
            header: GcHeader::new(GcObjType::Shape),
            proto,
            properties: Vec::new(),
            prop_hash: vec![HASH_CHAIN_END; hash_size as usize],
            hash_size,
            deleted_count: 0,
        }
    }

    /// Get the prototype value, if any.
    #[inline]
    pub fn proto(&self) -> Option<JsValue> {
        self.proto
    }

    /// Get the number of properties (including deleted slots).
    #[inline]
    pub fn property_count(&self) -> usize {
        self.properties.len()
    }

    /// Get the number of deleted property slots.
    #[inline]
    pub fn deleted_count(&self) -> u32 {
        self.deleted_count
    }

    /// Get a reference to the properties list.
    #[inline]
    pub fn properties(&self) -> &[ShapeProperty] {
        &self.properties
    }

    /// Find a property by atom, returning its index in the properties array.
    ///
    /// Returns `None` if the property is not found.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{Atom, PropertyFlags, Shape};
    ///
    /// let shape = Shape::new(None);
    /// let shape = shape.add_property(Atom::from_raw(1), PropertyFlags::DEFAULT_DATA);
    /// assert!(shape.find_property(Atom::from_raw(1)).is_some());
    /// assert!(shape.find_property(Atom::from_raw(2)).is_none());
    /// ```
    pub fn find_property(&self, atom: Atom) -> Option<usize> {
        if self.properties.is_empty() {
            return None;
        }

        let bucket = (atom.as_raw() % self.hash_size) as usize;
        let mut idx = self.prop_hash[bucket];

        while idx != HASH_CHAIN_END {
            let prop = &self.properties[idx as usize];
            if prop.atom == atom {
                return Some(idx as usize);
            }
            idx = prop.hash_next;
        }

        None
    }

    /// Create a new shape with an additional property.
    ///
    /// Returns a new shape; the original is not modified.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{Atom, PropertyFlags, Shape};
    ///
    /// let shape = Shape::new(None);
    /// let shape2 = shape.add_property(Atom::from_raw(1), PropertyFlags::DEFAULT_DATA);
    /// assert_eq!(shape2.property_count(), 1);
    /// ```
    pub fn add_property(&self, atom: Atom, flags: PropertyFlags) -> Self {
        let mut new_props = self.properties.clone();
        let new_len = new_props.len() + 1;

        // Determine if we need to grow the hash table
        let new_hash_size = if new_len as u32 > self.hash_size {
            next_power_of_two(new_len as u32)
        } else {
            self.hash_size
        };

        let needs_rehash = new_hash_size != self.hash_size;
        let mut new_hash = if needs_rehash {
            vec![HASH_CHAIN_END; new_hash_size as usize]
        } else {
            self.prop_hash.clone()
        };

        // Add the new property
        let new_idx = new_props.len() as u32;
        let bucket = (atom.as_raw() % new_hash_size) as usize;
        new_props.push(ShapeProperty {
            atom,
            flags,
            hash_next: new_hash[bucket],
        });
        new_hash[bucket] = new_idx;

        // If we resized, rehash all existing properties
        if needs_rehash {
            for (i, prop) in new_props.iter_mut().enumerate() {
                if i == new_idx as usize {
                    continue; // Already inserted above
                }
                let b = (prop.atom.as_raw() % new_hash_size) as usize;
                prop.hash_next = new_hash[b];
                new_hash[b] = i as u32;
            }
        }

        Self {
            header: GcHeader::new(GcObjType::Shape),
            proto: self.proto,
            properties: new_props,
            prop_hash: new_hash,
            hash_size: new_hash_size,
            deleted_count: self.deleted_count,
        }
    }
}

/// Round up to the next power of two (minimum 4).
fn next_power_of_two(n: u32) -> u32 {
    let p = n.next_power_of_two();
    p.max(4)
}

impl GcThing for Shape {
    fn gc_header(&self) -> &GcHeader {
        &self.header
    }

    fn trace(&self, visitor: &mut dyn FnMut(&GcHeader)) {
        // The prototype, if it is a GC-managed value, would need tracing.
        // For now we only trace if proto is an object (has ref count).
        // This is a simplified version; full tracing requires runtime support.
        let _ = visitor;
        // Prototype tracing will be connected when runtime is more complete.
    }
}

impl Clone for Shape {
    fn clone(&self) -> Self {
        Self {
            header: GcHeader::new(GcObjType::Shape),
            proto: self.proto,
            properties: self.properties.clone(),
            prop_hash: self.prop_hash.clone(),
            hash_size: self.hash_size,
            deleted_count: self.deleted_count,
        }
    }
}

impl fmt::Debug for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shape")
            .field("property_count", &self.properties.len())
            .field("hash_size", &self.hash_size)
            .field("deleted_count", &self.deleted_count)
            .field("proto", &self.proto)
            .finish()
    }
}

/// A property value stored on a [`JsObject`].
///
/// Can be either a plain data value or an accessor (getter/setter pair).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Property {
    /// A data property holding a single value.
    Value(JsValue),
    /// An accessor property with getter and/or setter functions.
    GetSet {
        /// The getter function, or `JsValue::UNDEFINED` if none.
        getter: JsValue,
        /// The setter function, or `JsValue::UNDEFINED` if none.
        setter: JsValue,
    },
}

impl Property {
    /// Create a data property with the given value.
    #[inline]
    pub fn data(value: JsValue) -> Self {
        Self::Value(value)
    }

    /// Create an accessor property with getter and setter.
    #[inline]
    pub fn accessor(getter: JsValue, setter: JsValue) -> Self {
        Self::GetSet { getter, setter }
    }
}

impl Default for Property {
    fn default() -> Self {
        Self::Value(JsValue::UNDEFINED)
    }
}

/// A class identifier for object type dispatch.
///
/// Each built-in object type (Object, Array, Function, etc.) has a unique
/// class ID used to dispatch type-specific behavior.
///
/// # Examples
///
/// ```
/// use rjs_core::{ClassId, CLASS_OBJECT, CLASS_ARRAY};
///
/// assert_ne!(CLASS_OBJECT, CLASS_ARRAY);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClassId(pub u16);

/// Plain object class.
pub const CLASS_OBJECT: ClassId = ClassId(0);
/// Array object class.
pub const CLASS_ARRAY: ClassId = ClassId(1);
/// Function object class.
pub const CLASS_FUNCTION: ClassId = ClassId(2);
/// Error object class.
pub const CLASS_ERROR: ClassId = ClassId(3);
/// Number wrapper object class.
pub const CLASS_NUMBER: ClassId = ClassId(4);
/// String wrapper object class.
pub const CLASS_STRING: ClassId = ClassId(5);
/// Boolean wrapper object class.
pub const CLASS_BOOLEAN: ClassId = ClassId(6);
/// RegExp object class.
pub const CLASS_REGEXP: ClassId = ClassId(7);
/// Date object class.
pub const CLASS_DATE: ClassId = ClassId(8);
/// Symbol wrapper object class.
pub const CLASS_SYMBOL: ClassId = ClassId(9);

/// Status of a generator object.
///
/// Mirrors the ECMAScript [[GeneratorState]] internal slot. Async generators
/// will share this enum; the placeholder variants are reserved for later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GenStatus {
    /// The generator has been created but has not started executing yet.
    #[default]
    SuspendedStart,
    /// The generator has yielded and is waiting for the next resumption.
    SuspendedYield,
    /// The generator is currently executing (`next`/`return`/`throw`
    /// re-entry is forbidden in this state and must throw a `TypeError`).
    Executing,
    /// The generator has completed (returned or threw). Subsequent calls
    /// to `next` return `{ value: undefined, done: true }`.
    Completed,
}

/// Saved VM state for a suspended generator object.
///
/// The actual frame representation lives in the `rjs-vm` crate; this struct
/// holds an opaque type-erased raw pointer to a `Box<SavedGeneratorFrame>`.
/// The VM module reconstructs the typed box via an unsafe cast on resume
/// and on drop. A raw pointer is used because `rjs-core` has no dependency
/// on `rjs-vm`.
///
/// # Safety
///
/// `inner` must either be null or point to a heap-allocated frame created
/// by the VM's generator helpers. Only the VM is permitted to read, write,
/// or drop this pointer.
#[derive(Debug, Default)]
pub struct GeneratorState {
    /// Current execution status of the generator.
    pub status: GenStatus,
    /// Opaque pointer to the VM-defined `SavedGeneratorFrame`. Null when
    /// the generator is `Completed`.
    pub inner: *mut u8,
}

// Generator objects are single-owner reference types; cloning is only used
// by `ObjectData::clone` which should never be hit for live generators.
impl Clone for GeneratorState {
    fn clone(&self) -> Self {
        Self {
            status: self.status,
            inner: std::ptr::null_mut(),
        }
    }
}

/// Current state of a promise per the ECMAScript Promise specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PromiseStateKind {
    /// The promise has not yet been resolved or rejected.
    #[default]
    Pending,
    /// The promise was fulfilled with a value.
    Fulfilled,
    /// The promise was rejected with a reason.
    Rejected,
}

/// A pending reaction on a promise.
///
/// Each `.then(onFulfilled, onRejected)` call creates up to two reactions
/// bound to a fresh result promise (the "capability"). When the source
/// promise settles, its reactions are drained into the microtask queue.
#[derive(Debug, Clone)]
pub struct PromiseReaction {
    /// The dependent promise whose state is driven by this reaction.
    pub capability: JsValue,
    /// Optional user handler function. `JsValue::UNDEFINED` means
    /// passthrough (propagate the source promise's settled value).
    pub handler: JsValue,
}

/// Internal state of a promise object.
#[derive(Debug, Clone, Default)]
pub struct PromiseState {
    /// Current settlement state.
    pub state: PromiseStateKind,
    /// Settled value (fulfillment value or rejection reason). Only
    /// meaningful when `state != Pending`.
    pub value: JsValue,
    /// Reactions to run on fulfillment.
    pub fulfill_reactions: Vec<PromiseReaction>,
    /// Reactions to run on rejection.
    pub reject_reactions: Vec<PromiseReaction>,
    /// Whether the rejection has been observed (via `.then`/`.catch`).
    /// Reserved for unhandled-rejection reporting (not currently wired).
    pub is_handled: bool,
}

/// Placeholder state for typed array / ArrayBuffer-backed views.
///
/// Phase D will populate this with buffer pointer, byte offset, length, and
/// element kind.
#[derive(Debug, Clone, Default)]
pub struct TypedArrayState {
    /// Reserved for Phase D.
    pub byte_offset: u32,
    /// Reserved for Phase D.
    pub length: u32,
}

/// Set of private brands attached to a class instance.
///
/// Phase C will populate this with unique private-name atoms used for brand
/// checks on private methods.
#[derive(Debug, Clone, Default)]
pub struct BrandSet {
    /// Brand atoms as raw `u32` values. Raw `u32` is used here to avoid a
    /// cyclic dependency with the atom module; the parser/runtime will
    /// interpret these as `Atom` values when the feature lands.
    pub brands: Vec<u32>,
}

/// Internal data associated with specific object types.
///
/// Most objects have no extra data (`None`). Specialized object types
/// such as arrays, functions, generators, and promises store additional state
/// here. Phase P introduces the full variant set; later phases flesh out the
/// placeholder state structs.
#[derive(Debug, Clone, Default)]
pub enum ObjectData {
    /// No internal data (plain object).
    #[default]
    None,
    /// Array internal data.
    Array {
        /// The array length. Stored separately from properties for
        /// fast access and spec-compliant length semantics.
        length: u32,
    },
    /// Function internal data (stub for later phases).
    Function {
        /// Placeholder for function bytecode reference.
        bytecode_index: u32,
    },
    /// Generator object state (reserved for Phase B).
    Generator(Box<GeneratorState>),
    /// Promise object state (reserved for Phase A).
    Promise(Box<PromiseState>),
    /// Date object: time value in milliseconds since Unix epoch, or NaN.
    Date(f64),
    /// Typed array / view state (reserved for Phase D).
    TypedArray(Box<TypedArrayState>),
    /// Private-brand set for class instances (reserved for Phase C).
    ClassBrand(BrandSet),
}

/// A JavaScript object.
///
/// Objects store their properties in a flat vector, indexed by the shape's
/// property descriptors. The shape provides O(1) property name lookup via
/// its hash table.
///
/// # Examples
///
/// ```
/// use rjs_core::{Shape, JsObject, CLASS_OBJECT, JsValue, PropertyFlags, Atom};
///
/// let shape = Shape::new(None);
/// let mut obj = JsObject::new(shape, CLASS_OBJECT);
/// assert!(obj.is_extensible());
/// ```
/// # Memory layout
///
/// `#[repr(C)]` is required so that the `GcHeader` is at offset 0, allowing
/// safe round-trip casts between `*mut GcHeader` and `*mut JsObject` in the
/// garbage collector.
#[repr(C)]
pub struct JsObject {
    header: GcHeader,
    shape: Shape,
    properties: Vec<Property>,
    class_id: ClassId,
    extensible: bool,
    data: ObjectData,
    /// Simple string-keyed property map used by the interpreter for runtime
    /// property access before the full atom-based property system is wired
    /// through the entire pipeline.
    simple_props: IndexMap<String, JsValue>,
    /// Per-property attribute flags for `simple_props`. Properties not present
    /// in this map default to `PropertyFlags::DEFAULT_DATA` (configurable,
    /// enumerable, writable).
    simple_prop_flags: HashMap<String, PropertyFlags>,
    /// Accessor (getter/setter) property map. Entries store `(getter, setter)`
    /// pairs where either may be `JsValue::UNDEFINED` if not defined.
    accessors: IndexMap<String, (JsValue, JsValue)>,
    /// Prototype chain link. Points to the prototype object, if any.
    /// Uses a raw pointer because the GC manages object lifetimes.
    proto: Option<*mut JsObject>,
    /// Raw byte buffer for `ArrayBuffer` / `TypedArray` storage. `None` for
    /// non-buffer objects.
    buffer_bytes: Option<Vec<u8>>,
}

impl JsObject {
    /// Create a new object with the given shape and class.
    ///
    /// The object starts with no property values and is extensible.
    pub fn new(shape: Shape, class_id: ClassId) -> Self {
        let prop_count = shape.property_count();
        Self {
            header: GcHeader::new(GcObjType::JsObject),
            shape,
            properties: vec![Property::default(); prop_count],
            class_id,
            extensible: true,
            data: ObjectData::None,
            simple_props: IndexMap::new(),
            simple_prop_flags: HashMap::new(),
            accessors: IndexMap::new(),
            proto: None,
            buffer_bytes: None,
        }
    }

    /// Create a new object with specific internal data.
    pub fn with_data(shape: Shape, class_id: ClassId, data: ObjectData) -> Self {
        let prop_count = shape.property_count();
        Self {
            header: GcHeader::new(GcObjType::JsObject),
            shape,
            properties: vec![Property::default(); prop_count],
            class_id,
            extensible: true,
            data,
            simple_props: IndexMap::new(),
            simple_prop_flags: HashMap::new(),
            accessors: IndexMap::new(),
            proto: None,
            buffer_bytes: None,
        }
    }

    /// Get a reference to the underlying byte buffer, if this object is an
    /// `ArrayBuffer`.
    #[inline]
    pub fn buffer_data(&self) -> Option<&[u8]> {
        self.buffer_bytes.as_deref()
    }

    /// Get a mutable reference to the underlying byte buffer, if any.
    #[inline]
    pub fn buffer_data_mut(&mut self) -> Option<&mut [u8]> {
        self.buffer_bytes.as_deref_mut()
    }

    /// Install a byte buffer on this object, marking it as an ArrayBuffer.
    #[inline]
    pub fn set_buffer(&mut self, bytes: Vec<u8>) {
        self.buffer_bytes = Some(bytes);
    }

    /// Take ownership of the underlying byte buffer, leaving an empty `Vec`
    /// in its place. Used by `ArrayBuffer.prototype.transfer` to hand off
    /// the backing store without copying.
    #[inline]
    pub fn take_buffer_bytes(&mut self) -> Vec<u8> {
        self.buffer_bytes.take().unwrap_or_default()
    }

    /// Resize the underlying byte buffer in place, preserving capacity when
    /// possible. Used by `ArrayBuffer.prototype.resize` for resizable
    /// buffers.
    #[inline]
    pub fn resize_buffer(&mut self, new_len: usize) {
        if let Some(bytes) = self.buffer_bytes.as_mut() {
            bytes.resize(new_len, 0u8);
        } else {
            self.buffer_bytes = Some(vec![0u8; new_len]);
        }
    }

    /// Get the class ID of this object.
    #[inline]
    pub fn class_id(&self) -> ClassId {
        self.class_id
    }

    /// Check if this object is extensible (new properties can be added).
    #[inline]
    pub fn is_extensible(&self) -> bool {
        self.extensible
    }

    /// Prevent new properties from being added to this object.
    #[inline]
    pub fn prevent_extensions(&mut self) {
        self.extensible = false;
    }

    /// Get a reference to the object's shape.
    #[inline]
    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// Get a reference to the internal data.
    #[inline]
    pub fn data(&self) -> &ObjectData {
        &self.data
    }

    /// Get a mutable reference to the internal data.
    #[inline]
    pub fn data_mut(&mut self) -> &mut ObjectData {
        &mut self.data
    }

    /// Look up a property by atom name, returning its value if found.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{Shape, JsObject, CLASS_OBJECT, JsValue, PropertyFlags, Property, Atom};
    ///
    /// let shape = Shape::new(None);
    /// let shape = shape.add_property(Atom::from_raw(1), PropertyFlags::DEFAULT_DATA);
    /// let mut obj = JsObject::new(shape, CLASS_OBJECT);
    /// obj.set_property_value(0, JsValue::new_int(42));
    /// assert_eq!(obj.get_property(Atom::from_raw(1)), Some(&Property::Value(JsValue::new_int(42))));
    /// ```
    pub fn get_property(&self, atom: Atom) -> Option<&Property> {
        self.shape
            .find_property(atom)
            .map(|idx| &self.properties[idx])
    }

    /// Set the property value at a given index.
    ///
    /// The index corresponds to the property's position in the shape.
    ///
    /// # Panics
    ///
    /// Panics if `index` is out of bounds.
    pub fn set_property_value(&mut self, index: usize, value: JsValue) {
        self.properties[index] = Property::Value(value);
    }

    /// Add a new property to this object, transitioning to a new shape.
    ///
    /// Returns the index of the new property, or `None` if the object is
    /// not extensible.
    pub fn define_property(
        &mut self,
        atom: Atom,
        flags: PropertyFlags,
        value: Property,
    ) -> Option<usize> {
        if !self.extensible {
            return None;
        }

        self.shape = self.shape.add_property(atom, flags);
        self.properties.push(value);
        Some(self.properties.len() - 1)
    }

    /// Get the number of properties on this object.
    #[inline]
    pub fn property_count(&self) -> usize {
        self.properties.len()
    }

    /// Look up a property by string name, walking the prototype chain.
    ///
    /// Checks own properties first, then traverses the prototype chain until
    /// the property is found or the chain ends.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{Shape, JsObject, CLASS_OBJECT, JsValue};
    ///
    /// let shape = Shape::new(None);
    /// let mut obj = JsObject::new(shape, CLASS_OBJECT);
    /// obj.set_property_by_name("x".to_owned(), JsValue::new_int(42));
    /// assert_eq!(obj.get_property_by_name("x"), Some(JsValue::new_int(42)));
    /// ```
    pub fn get_property_by_name(&self, name: &str) -> Option<JsValue> {
        // Check own properties first
        if let Some(val) = self.simple_props.get(name) {
            return Some(*val);
        }
        // Walk prototype chain
        let mut proto = self.proto;
        while let Some(p) = proto {
            // SAFETY: The proto pointer is managed by the GC and remains valid
            // as long as the object graph is alive.
            let proto_obj = unsafe { &*p };
            if let Some(val) = proto_obj.simple_props.get(name) {
                return Some(*val);
            }
            proto = proto_obj.proto;
        }
        None
    }

    /// Look up an own property by string name (does not walk prototype chain).
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{Shape, JsObject, CLASS_OBJECT, JsValue};
    ///
    /// let shape = Shape::new(None);
    /// let mut obj = JsObject::new(shape, CLASS_OBJECT);
    /// obj.set_property_by_name("x".to_owned(), JsValue::new_int(42));
    /// assert_eq!(obj.get_own_property_by_name("x"), Some(JsValue::new_int(42)));
    /// ```
    #[inline]
    pub fn get_own_property_by_name(&self, name: &str) -> Option<JsValue> {
        self.simple_props.get(name).copied()
    }

    /// Set a property by string name using the simple property map.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::{Shape, JsObject, CLASS_OBJECT, JsValue};
    ///
    /// let shape = Shape::new(None);
    /// let mut obj = JsObject::new(shape, CLASS_OBJECT);
    /// obj.set_property_by_name("y".to_owned(), JsValue::new_int(10));
    /// assert_eq!(obj.get_property_by_name("y"), Some(JsValue::new_int(10)));
    /// ```
    #[inline]
    pub fn set_property_by_name(&mut self, name: String, value: JsValue) {
        self.simple_props.insert(name, value);
    }

    /// Delete an own property by string name, returning whether it existed.
    ///
    /// Check if a property exists by string name (walks prototype chain).
    #[inline]
    pub fn has_property_by_name(&self, name: &str) -> bool {
        self.get_property_by_name(name).is_some() || self.get_accessor(name).is_some()
    }

    /// Check if an own property exists by string name (does not walk prototype chain).
    #[inline]
    pub fn has_own_property_by_name(&self, name: &str) -> bool {
        self.simple_props.contains_key(name) || self.accessors.contains_key(name)
    }

    /// Look up an accessor property (getter/setter pair) by name, walking
    /// the prototype chain. Returns `Some((getter, setter))` if found.
    pub fn get_accessor(&self, name: &str) -> Option<(JsValue, JsValue)> {
        if let Some(&(g, s)) = self.accessors.get(name) {
            return Some((g, s));
        }
        let mut proto = self.proto;
        while let Some(p) = proto {
            let proto_obj = unsafe { &*p };
            if let Some(&(g, s)) = proto_obj.accessors.get(name) {
                return Some((g, s));
            }
            proto = proto_obj.proto;
        }
        None
    }

    /// Look up an own accessor property (does not walk prototype chain).
    #[inline]
    pub fn get_own_accessor(&self, name: &str) -> Option<(JsValue, JsValue)> {
        self.accessors.get(name).copied()
    }

    /// Return an iterator over accessor property keys (if any).
    pub fn accessor_keys(&self) -> Option<impl Iterator<Item = &String>> {
        if self.accessors.is_empty() {
            None
        } else {
            Some(self.accessors.keys())
        }
    }

    /// Remove a data property by name (from simple_props and simple_prop_flags).
    /// Used when converting a data property to an accessor.
    pub fn remove_data_property(&mut self, name: &str) {
        self.simple_props.shift_remove(name);
        // Keep the flags since they may carry enumerable/configurable state
    }

    /// Remove an accessor property by name.
    /// Used when converting an accessor property to a data property.
    pub fn remove_accessor_property(&mut self, name: &str) {
        self.accessors.shift_remove(name);
        // Keep the flags since they may carry enumerable/configurable state
    }

    /// Define a getter for the given property name.
    pub fn define_getter(&mut self, name: String, getter: JsValue) {
        // Remove any data property with the same name (accessor replaces data)
        self.simple_props.shift_remove(&name);
        let entry = self
            .accessors
            .entry(name)
            .or_insert((JsValue::UNDEFINED, JsValue::UNDEFINED));
        entry.0 = getter;
    }

    /// Define a setter for the given property name.
    pub fn define_setter(&mut self, name: String, setter: JsValue) {
        // Remove any data property with the same name (accessor replaces data)
        self.simple_props.shift_remove(&name);
        let entry = self
            .accessors
            .entry(name)
            .or_insert((JsValue::UNDEFINED, JsValue::UNDEFINED));
        entry.1 = setter;
    }

    /// Get a reference to the simple properties map.
    #[inline]
    pub fn simple_props(&self) -> &IndexMap<String, JsValue> {
        &self.simple_props
    }

    /// Set the prototype of this object.
    #[inline]
    pub fn set_proto(&mut self, proto: *mut JsObject) {
        self.proto = Some(proto);
    }

    /// Clear the prototype link, making this object's prototype `null`.
    #[inline]
    pub fn clear_proto(&mut self) {
        self.proto = None;
    }

    /// Check if explicit property flags exist for a given key.
    pub fn simple_prop_flags_contains(&self, name: &str) -> bool {
        self.simple_prop_flags.contains_key(name)
    }

    /// Get the prototype pointer of this object, if any.
    #[inline]
    pub fn get_proto(&self) -> Option<*mut JsObject> {
        self.proto
    }

    /// Get the property flags for a named property. Returns
    /// `PropertyFlags::DEFAULT_DATA` if no explicit flags have been set.
    #[inline]
    pub fn get_property_flags(&self, name: &str) -> PropertyFlags {
        self.simple_prop_flags
            .get(name)
            .copied()
            .unwrap_or(PropertyFlags::DEFAULT_DATA)
    }

    /// Set property flags for a named property.
    #[inline]
    pub fn set_property_flags(&mut self, name: String, flags: PropertyFlags) {
        self.simple_prop_flags.insert(name, flags);
    }

    /// Set a property with explicit flags. If the property already exists and
    /// is non-configurable, the operation may be constrained per the spec.
    pub fn set_property_with_flags(&mut self, name: String, value: JsValue, flags: PropertyFlags) {
        self.simple_props.insert(name.clone(), value);
        self.simple_prop_flags.insert(name, flags);
    }

    /// Remove a property by name. Returns `true` if the property existed and
    /// was configurable (i.e. the deletion succeeded).
    pub fn delete_property_by_name(&mut self, name: &str) -> bool {
        let flags = self.get_property_flags(name);
        if !flags.contains(PropertyFlags::CONFIGURABLE)
            && (self.simple_props.contains_key(name) || self.accessors.contains_key(name))
        {
            return false;
        }
        self.simple_props.shift_remove(name);
        self.simple_prop_flags.remove(name);
        self.accessors.shift_remove(name);
        true
    }

    /// Get a reference to the property flags map.
    #[inline]
    pub fn simple_prop_flags(&self) -> &HashMap<String, PropertyFlags> {
        &self.simple_prop_flags
    }

    /// Freeze this object: make all own data properties non-writable and
    /// non-configurable, make all accessor properties non-configurable,
    /// then prevent extensions.
    pub fn freeze(&mut self) {
        // Freeze data properties: remove WRITABLE and CONFIGURABLE
        let keys: Vec<String> = self.simple_props.keys().cloned().collect();
        for key in keys {
            let existing = self.get_property_flags(&key);
            let new_flags = PropertyFlags::from_raw(
                existing.bits()
                    & !(PropertyFlags::WRITABLE.bits() | PropertyFlags::CONFIGURABLE.bits()),
            );
            self.simple_prop_flags.insert(key, new_flags);
        }
        // Freeze accessor properties: remove CONFIGURABLE (accessors have no writable)
        let accessor_keys: Vec<String> = self.accessors.keys().cloned().collect();
        for key in accessor_keys {
            let existing = self.get_property_flags(&key);
            let new_flags =
                PropertyFlags::from_raw(existing.bits() & !PropertyFlags::CONFIGURABLE.bits());
            self.simple_prop_flags.insert(key, new_flags);
        }
        self.extensible = false;
    }

    /// Seal this object: make all own properties non-configurable, then
    /// prevent extensions.
    pub fn seal(&mut self) {
        let keys: Vec<String> = self.simple_props.keys().cloned().collect();
        for key in keys {
            let existing = self.get_property_flags(&key);
            let new_flags =
                PropertyFlags::from_raw(existing.bits() & !PropertyFlags::CONFIGURABLE.bits());
            self.simple_prop_flags.insert(key, new_flags);
        }
        // Seal accessor properties too
        let accessor_keys: Vec<String> = self.accessors.keys().cloned().collect();
        for key in accessor_keys {
            let existing = self.get_property_flags(&key);
            let new_flags =
                PropertyFlags::from_raw(existing.bits() & !PropertyFlags::CONFIGURABLE.bits());
            self.simple_prop_flags.insert(key, new_flags);
        }
        self.extensible = false;
    }

    /// Check if this object is frozen: non-extensible with all properties
    /// non-writable and non-configurable.
    pub fn is_frozen(&self) -> bool {
        if self.extensible {
            return false;
        }
        // Check data properties
        let data_ok = self.simple_props.keys().all(|key| {
            let flags = self.get_property_flags(key);
            !flags.contains(PropertyFlags::CONFIGURABLE) && !flags.contains(PropertyFlags::WRITABLE)
        });
        if !data_ok {
            return false;
        }
        // Check accessor properties (no writable check needed for accessors)
        self.accessors.keys().all(|key| {
            // Only check accessors not already covered by simple_props
            if self.simple_props.contains_key(key) {
                return true;
            }
            let flags = self.get_property_flags(key);
            !flags.contains(PropertyFlags::CONFIGURABLE)
        })
    }

    /// Check if this object is sealed: non-extensible with all properties
    /// non-configurable.
    pub fn is_sealed(&self) -> bool {
        if self.extensible {
            return false;
        }
        let data_ok = self.simple_props.keys().all(|key| {
            let flags = self.get_property_flags(key);
            !flags.contains(PropertyFlags::CONFIGURABLE)
        });
        if !data_ok {
            return false;
        }
        // Check accessor properties
        self.accessors.keys().all(|key| {
            if self.simple_props.contains_key(key) {
                return true;
            }
            let flags = self.get_property_flags(key);
            !flags.contains(PropertyFlags::CONFIGURABLE)
        })
    }

    /// Return all own string-keyed property names (including non-enumerable).
    pub fn own_property_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.simple_props.keys().cloned().collect();
        for k in self.accessors.keys() {
            if !names.contains(k) {
                names.push(k.clone());
            }
        }
        names
    }

    /// Return own enumerable string-keyed property names.
    pub fn own_enumerable_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .simple_props
            .keys()
            .filter(|k| {
                let flags = self.get_property_flags(k);
                flags.contains(PropertyFlags::ENUMERABLE)
            })
            .cloned()
            .collect();
        // Accessor properties are enumerable by default
        for k in self.accessors.keys() {
            if !keys.contains(k) {
                let flags = self.get_property_flags(k);
                if flags.contains(PropertyFlags::ENUMERABLE)
                    || !self.simple_prop_flags.contains_key(k)
                {
                    keys.push(k.clone());
                }
            }
        }
        keys
    }
}

/// Visit a `JsValue` if it holds an object pointer, calling `visitor` on
/// the object's `GcHeader`. Non-object values are silently ignored.
///
/// # Safety
///
/// The pointer inside `val` must have been produced by `alloc_object` (i.e.
/// points to a `#[repr(C)] JsObject` whose first field is a `GcHeader`).
fn trace_value(val: &JsValue, visitor: &mut dyn FnMut(&GcHeader)) {
    if val.is_object()
        && let Some(ptr) = val.as_ptr()
    {
        let obj = ptr.cast::<JsObject>();
        if !obj.is_null() {
            // SAFETY: caller guarantees the pointer came from alloc_object.
            visitor(unsafe { (*obj).gc_header() });
        }
    }
}

impl GcThing for JsObject {
    fn gc_header(&self) -> &GcHeader {
        &self.header
    }

    fn trace(&self, visitor: &mut dyn FnMut(&GcHeader)) {
        // NOTE: Shape is an inline field of JsObject, not a separate
        // GC allocation. We do NOT call visitor on it because the GC
        // would try to cast its header back to a JsObject. The shape
        // is kept alive by the owning JsObject and dropped with it.

        // Trace property values that hold object pointers.
        for prop in &self.properties {
            match prop {
                Property::Value(v) => trace_value(v, visitor),
                Property::GetSet { getter, setter } => {
                    trace_value(getter, visitor);
                    trace_value(setter, visitor);
                }
            }
        }

        // Trace simple_props values that hold object pointers.
        for val in self.simple_props.values() {
            trace_value(val, visitor);
        }

        // Trace accessor property values (getter/setter closures).
        for (getter, setter) in self.accessors.values() {
            trace_value(getter, visitor);
            trace_value(setter, visitor);
        }

        // Trace prototype.
        if let Some(proto_ptr) = self.proto
            && !proto_ptr.is_null()
        {
            // SAFETY: proto points to a live JsObject with a GcHeader.
            visitor(unsafe { (*proto_ptr).gc_header() });
        }

        // Trace ObjectData internals that hold JsValues.
        match &self.data {
            ObjectData::Promise(ps) => {
                trace_value(&ps.value, visitor);
                for reaction in ps
                    .fulfill_reactions
                    .iter()
                    .chain(ps.reject_reactions.iter())
                {
                    trace_value(&reaction.capability, visitor);
                    trace_value(&reaction.handler, visitor);
                }
            }
            ObjectData::None
            | ObjectData::Array { .. }
            | ObjectData::Function { .. }
            | ObjectData::Generator(_)
            | ObjectData::Date(_)
            | ObjectData::TypedArray(_)
            | ObjectData::ClassBrand(_) => {}
        }
    }
}

impl fmt::Debug for JsObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsObject")
            .field("class_id", &self.class_id)
            .field("extensible", &self.extensible)
            .field("property_count", &self.properties.len())
            .field("data", &self.data)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_create_property_flags() {
        let flags =
            PropertyFlags::CONFIGURABLE | PropertyFlags::ENUMERABLE | PropertyFlags::WRITABLE;
        assert!(flags.contains(PropertyFlags::CONFIGURABLE));
        assert!(flags.contains(PropertyFlags::ENUMERABLE));
        assert!(flags.contains(PropertyFlags::WRITABLE));
        assert!(!flags.contains(PropertyFlags::GETSET));
    }

    #[test]
    fn test_should_combine_flags_with_bitor() {
        let mut flags = PropertyFlags::CONFIGURABLE;
        flags |= PropertyFlags::ENUMERABLE;
        assert!(flags.contains(PropertyFlags::CONFIGURABLE));
        assert!(flags.contains(PropertyFlags::ENUMERABLE));
    }

    #[test]
    fn test_should_create_empty_shape() {
        let shape = Shape::new(None);
        assert_eq!(shape.property_count(), 0);
        assert!(shape.proto().is_none());
        assert_eq!(shape.deleted_count(), 0);
    }

    #[test]
    fn test_should_create_shape_with_proto() {
        let proto = JsValue::new_int(1); // simplified; real proto would be an object
        let shape = Shape::new(Some(proto));
        assert!(shape.proto().is_some());
    }

    #[test]
    fn test_should_add_property_to_shape() {
        let shape = Shape::new(None);
        let atom = Atom::from_raw(10);
        let shape2 = shape.add_property(atom, PropertyFlags::DEFAULT_DATA);
        assert_eq!(shape2.property_count(), 1);
        assert_eq!(shape.property_count(), 0); // original unchanged
    }

    #[test]
    fn test_should_find_property_in_shape() {
        let shape = Shape::new(None);
        let a1 = Atom::from_raw(10);
        let a2 = Atom::from_raw(20);
        let a3 = Atom::from_raw(30);

        let shape = shape.add_property(a1, PropertyFlags::DEFAULT_DATA);
        let shape = shape.add_property(a2, PropertyFlags::DEFAULT_DATA);
        let shape = shape.add_property(a3, PropertyFlags::CONFIGURABLE);

        assert_eq!(shape.find_property(a1), Some(0));
        assert_eq!(shape.find_property(a2), Some(1));
        assert_eq!(shape.find_property(a3), Some(2));
        assert_eq!(shape.find_property(Atom::from_raw(99)), None);
    }

    #[test]
    fn test_should_find_property_in_empty_shape() {
        let shape = Shape::new(None);
        assert_eq!(shape.find_property(Atom::from_raw(1)), None);
    }

    #[test]
    fn test_should_handle_many_properties_in_shape() {
        let mut shape = Shape::new(None);
        for i in 1..=50 {
            shape = shape.add_property(Atom::from_raw(i), PropertyFlags::DEFAULT_DATA);
        }
        assert_eq!(shape.property_count(), 50);

        for i in 1..=50 {
            assert_eq!(
                shape.find_property(Atom::from_raw(i)),
                Some((i - 1) as usize)
            );
        }
    }

    #[test]
    fn test_should_create_data_property() {
        let prop = Property::data(JsValue::new_int(42));
        assert!(matches!(prop, Property::Value(v) if v.as_int() == Some(42)));
    }

    #[test]
    fn test_should_create_accessor_property() {
        let getter = JsValue::new_int(1);
        let setter = JsValue::new_int(2);
        let prop = Property::accessor(getter, setter);
        assert!(matches!(prop, Property::GetSet { .. }));
    }

    #[test]
    fn test_should_create_plain_object() {
        let shape = Shape::new(None);
        let obj = JsObject::new(shape, CLASS_OBJECT);
        assert_eq!(obj.class_id(), CLASS_OBJECT);
        assert!(obj.is_extensible());
        assert_eq!(obj.property_count(), 0);
    }

    #[test]
    fn test_should_create_array_object() {
        let shape = Shape::new(None);
        let obj = JsObject::with_data(shape, CLASS_ARRAY, ObjectData::Array { length: 0 });
        assert_eq!(obj.class_id(), CLASS_ARRAY);
        assert!(matches!(obj.data(), ObjectData::Array { length: 0 }));
    }

    #[test]
    fn test_should_define_and_get_property() {
        let shape = Shape::new(None);
        let mut obj = JsObject::new(shape, CLASS_OBJECT);
        let atom = Atom::from_raw(10);

        let idx = obj.define_property(
            atom,
            PropertyFlags::DEFAULT_DATA,
            Property::data(JsValue::new_int(42)),
        );
        assert_eq!(idx, Some(0));
        assert_eq!(obj.property_count(), 1);

        let prop = obj.get_property(atom);
        assert!(matches!(prop, Some(Property::Value(v)) if v.as_int() == Some(42)));
    }

    #[test]
    fn test_should_set_property_value_by_index() {
        let shape = Shape::new(None);
        let shape = shape.add_property(Atom::from_raw(1), PropertyFlags::DEFAULT_DATA);
        let mut obj = JsObject::new(shape, CLASS_OBJECT);

        obj.set_property_value(0, JsValue::new_int(99));
        let prop = obj.get_property(Atom::from_raw(1));
        assert!(matches!(prop, Some(Property::Value(v)) if v.as_int() == Some(99)));
    }

    #[test]
    fn test_should_prevent_extensions() {
        let shape = Shape::new(None);
        let mut obj = JsObject::new(shape, CLASS_OBJECT);
        assert!(obj.is_extensible());

        obj.prevent_extensions();
        assert!(!obj.is_extensible());

        let result = obj.define_property(
            Atom::from_raw(1),
            PropertyFlags::DEFAULT_DATA,
            Property::data(JsValue::new_int(1)),
        );
        assert!(result.is_none());
    }

    #[test]
    fn test_should_implement_gc_thing_for_object() {
        let shape = Shape::new(None);
        let obj = JsObject::new(shape, CLASS_OBJECT);
        assert_eq!(obj.gc_header().ref_count(), 1);
        assert_eq!(obj.gc_header().obj_type(), GcObjType::JsObject);
    }

    #[test]
    fn test_should_implement_gc_thing_for_shape() {
        let shape = Shape::new(None);
        assert_eq!(shape.gc_header().ref_count(), 1);
        assert_eq!(shape.gc_header().obj_type(), GcObjType::Shape);
    }

    #[test]
    fn test_should_debug_format_object() {
        let shape = Shape::new(None);
        let obj = JsObject::new(shape, CLASS_OBJECT);
        let dbg = format!("{obj:?}");
        assert!(dbg.contains("JsObject"));
        assert!(dbg.contains("class_id"));
    }

    #[test]
    fn test_should_debug_format_shape() {
        let shape = Shape::new(None);
        let dbg = format!("{shape:?}");
        assert!(dbg.contains("Shape"));
    }

    #[test]
    fn test_should_distinguish_class_ids() {
        assert_ne!(CLASS_OBJECT, CLASS_ARRAY);
        assert_ne!(CLASS_ARRAY, CLASS_FUNCTION);
        assert_eq!(CLASS_OBJECT, ClassId(0));
    }

    #[test]
    fn test_should_default_property_to_undefined() {
        let prop = Property::default();
        assert!(matches!(prop, Property::Value(v) if v.is_undefined()));
    }

    #[test]
    fn test_should_default_object_data_to_none() {
        let data = ObjectData::default();
        assert!(matches!(data, ObjectData::None));
    }

    #[test]
    fn test_should_mutate_object_data() {
        let shape = Shape::new(None);
        let mut obj = JsObject::with_data(shape, CLASS_ARRAY, ObjectData::Array { length: 0 });

        if let ObjectData::Array { length } = obj.data_mut() {
            *length = 10;
        }

        assert!(matches!(obj.data(), ObjectData::Array { length: 10 }));
    }

    #[test]
    fn test_should_clone_shape() {
        let shape = Shape::new(None);
        let shape = shape.add_property(Atom::from_raw(1), PropertyFlags::DEFAULT_DATA);
        let cloned = shape.clone();
        assert_eq!(cloned.property_count(), 1);
        assert!(cloned.find_property(Atom::from_raw(1)).is_some());
        // Cloned shape has fresh GC header
        assert_eq!(cloned.gc_header().ref_count(), 1);
    }
}
