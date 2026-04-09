//! Core engine for rjs: values, objects, GC, runtime, and context.
//!
//! This crate provides the fundamental data structures for the rjs JavaScript
//! engine, including the NaN-boxed value representation, garbage collector with
//! reference counting and cycle detection, and the atom (string interning) table.

#![warn(missing_docs, missing_debug_implementations)]

mod atom;
mod bigint;
mod error;
mod gc;
pub mod module;
mod object;
mod runtime;
mod string;
mod symbol;
mod value;

pub use atom::{ATOM_EMPTY_STRING, Atom, AtomTable, AtomType};
pub use bigint::JsBigInt;
pub use error::{JsError, Result};
pub use gc::{GcHeader, GcMark, GcObjType, GcPtr, GcState, GcThing, GcTracer};
pub use object::{
    BrandSet, CLASS_ARRAY, CLASS_BOOLEAN, CLASS_DATE, CLASS_ERROR, CLASS_FUNCTION, CLASS_NUMBER,
    CLASS_OBJECT, CLASS_REGEXP, CLASS_STRING, CLASS_SYMBOL, ClassId, GenStatus, GeneratorState,
    JsObject, ObjectData, PromiseReaction, PromiseState, PromiseStateKind, Property, PropertyFlags,
    Shape, ShapeProperty,
};
pub use runtime::{ClassDef, Job, JsContext, JsRuntime};
pub use string::{JsString, JsStringKind};
pub use symbol::{JsSymbol, USER_SYMBOL_ID_START};
pub use value::{JsTag, JsValue};
