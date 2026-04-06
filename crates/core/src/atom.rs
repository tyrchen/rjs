//! Atom table for string interning.
//!
//! An [`Atom`] is a 32-bit index into the [`AtomTable`], representing an interned
//! string. Atoms enable O(1) string comparison by identity and reduce memory usage
//! by deduplicating identical strings.
//!
//! Pre-defined atoms for JavaScript keywords and well-known strings are allocated
//! at startup and never freed.

use std::fmt;

/// An interned string identifier: a 32-bit index into the atom table.
///
/// Two atoms are equal if and only if they refer to the same interned string.
/// Atoms are `Copy` and cheap to pass around.
///
/// # Examples
///
/// ```
/// use rjs_core::{Atom, AtomTable};
///
/// let mut table = AtomTable::new();
/// let a1 = table.intern("hello");
/// let a2 = table.intern("hello");
/// assert_eq!(a1, a2);
///
/// let a3 = table.intern("world");
/// assert_ne!(a1, a3);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Atom(u32);

impl Atom {
    /// The invalid/empty atom (index 0).
    pub const NONE: Self = Self(0);

    /// Create an atom from a raw index (for internal use).
    #[inline]
    pub const fn from_raw(index: u32) -> Self {
        Self(index)
    }

    /// Get the raw index value.
    #[inline]
    pub const fn as_raw(self) -> u32 {
        self.0
    }

    /// Check if this is a pre-defined atom that should never be freed.
    #[inline]
    pub fn is_predefined(self) -> bool {
        self.0 < PREDEFINED_ATOM_COUNT
    }
}

impl fmt::Debug for Atom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Atom({})", self.0)
    }
}

impl fmt::Display for Atom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The type of an atom entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomType {
    /// A regular string atom.
    String,
    /// A globally unique symbol (e.g., `Symbol("description")`).
    Symbol,
    /// A private name for class private fields (`#name`).
    PrivateName,
}

/// A single entry in the atom table.
#[derive(Debug)]
struct AtomEntry {
    /// The interned string value.
    string: String,
    /// Precomputed hash of the string.
    hash: u32,
    /// Next entry in the hash chain (0 = end of chain).
    hash_next: u32,
    /// Reference count (0 for pre-defined atoms = never freed).
    ref_count: u32,
    /// The type of this atom.
    atom_type: AtomType,
}

/// The atom table: a hash-based string interning table.
///
/// Provides O(1) amortized lookup and insertion of strings, returning
/// unique [`Atom`] identifiers that enable O(1) string comparison.
pub struct AtomTable {
    /// Atom entries indexed by atom value. Index 0 is reserved (empty string).
    entries: Vec<Option<AtomEntry>>,
    /// Hash table mapping hash values to atom indices.
    hash_table: Vec<u32>,
    /// Free list of recycled atom indices.
    free_list: Vec<u32>,
}

/// Pre-defined atom for the empty string `""`.
pub const ATOM_EMPTY_STRING: Atom = Atom(0);

/// Number of pre-defined atoms. These are never freed.
const PREDEFINED_ATOM_COUNT: u32 = 1;

/// Predefined atom strings, indexed by atom value.
const PREDEFINED_ATOMS: &[&str] = &[
    "", // ATOM_EMPTY_STRING = 0
];

/// Default hash table size (must be power of 2).
const INITIAL_HASH_SIZE: usize = 256;

impl AtomTable {
    /// Create a new atom table with pre-defined atoms.
    ///
    /// ```
    /// use rjs_core::{AtomTable, ATOM_EMPTY_STRING};
    ///
    /// let table = AtomTable::new();
    /// assert_eq!(table.get_str(ATOM_EMPTY_STRING), Some(""));
    /// ```
    pub fn new() -> Self {
        let mut table = Self {
            entries: Vec::new(),
            hash_table: vec![0; INITIAL_HASH_SIZE],
            free_list: Vec::new(),
        };

        // Insert pre-defined atoms
        for &s in PREDEFINED_ATOMS {
            table.insert_predefined(s);
        }

        table
    }

    /// Intern a string, returning its atom. If the string is already
    /// interned, returns the existing atom and increments its ref count.
    ///
    /// ```
    /// use rjs_core::AtomTable;
    ///
    /// let mut table = AtomTable::new();
    /// let a1 = table.intern("hello");
    /// let a2 = table.intern("hello");
    /// assert_eq!(a1, a2);
    /// ```
    pub fn intern(&mut self, s: &str) -> Atom {
        self.intern_typed(s, AtomType::String)
    }

    /// Intern a string with a specific atom type.
    pub fn intern_typed(&mut self, s: &str, atom_type: AtomType) -> Atom {
        let hash = hash_string(s);

        // Search for existing atom
        if let Some(atom) = self.find(s, hash, atom_type) {
            // Increment ref count for non-predefined atoms
            if let Some(entry) = &mut self.entries[atom.as_raw() as usize]
                && !atom.is_predefined()
            {
                entry.ref_count += 1;
            }
            return atom;
        }

        // Insert new atom
        self.insert(s.to_owned(), hash, atom_type)
    }

    /// Get the string value of an atom.
    ///
    /// Returns `None` if the atom index is out of bounds or has been freed.
    pub fn get_str(&self, atom: Atom) -> Option<&str> {
        self.entries
            .get(atom.as_raw() as usize)
            .and_then(|e| e.as_ref())
            .map(|e| e.string.as_str())
    }

    /// Get the type of an atom.
    pub fn get_type(&self, atom: Atom) -> Option<AtomType> {
        self.entries
            .get(atom.as_raw() as usize)
            .and_then(|e| e.as_ref())
            .map(|e| e.atom_type)
    }

    /// Increment the reference count of an atom.
    ///
    /// Does nothing for pre-defined atoms.
    pub fn dup(&mut self, atom: Atom) {
        if atom.is_predefined() {
            return;
        }
        if let Some(Some(entry)) = self.entries.get_mut(atom.as_raw() as usize) {
            entry.ref_count += 1;
        }
    }

    /// Decrement the reference count of an atom. Frees it if the count
    /// reaches zero.
    ///
    /// Does nothing for pre-defined atoms.
    pub fn free(&mut self, atom: Atom) {
        if atom.is_predefined() {
            return;
        }
        let idx = atom.as_raw() as usize;
        let should_free = if let Some(Some(entry)) = self.entries.get_mut(idx) {
            entry.ref_count = entry.ref_count.saturating_sub(1);
            entry.ref_count == 0
        } else {
            false
        };

        if should_free {
            self.remove(atom);
        }
    }

    /// Get the total number of active atoms.
    pub fn len(&self) -> usize {
        self.entries.iter().filter(|e| e.is_some()).count()
    }

    /// Check if the atom table is empty (no atoms, not even predefined).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // -- Internal methods --

    fn insert_predefined(&mut self, s: &str) {
        let hash = hash_string(s);
        let idx = self.entries.len() as u32;
        let bucket = (hash as usize) & (self.hash_table.len() - 1);

        let entry = AtomEntry {
            string: s.to_owned(),
            hash,
            hash_next: self.hash_table[bucket],
            ref_count: 0, // predefined atoms are never freed
            atom_type: AtomType::String,
        };

        self.hash_table[bucket] = idx + 1; // +1 because 0 means "end of chain"
        self.entries.push(Some(entry));
    }

    fn find(&self, s: &str, hash: u32, atom_type: AtomType) -> Option<Atom> {
        let bucket = (hash as usize) & (self.hash_table.len() - 1);
        let mut idx = self.hash_table[bucket];

        while idx != 0 {
            let entry_idx = (idx - 1) as usize;
            if let Some(entry) = &self.entries[entry_idx] {
                if entry.hash == hash && entry.atom_type == atom_type && entry.string == s {
                    return Some(Atom::from_raw(entry_idx as u32));
                }
                idx = entry.hash_next;
            } else {
                break;
            }
        }

        None
    }

    fn insert(&mut self, s: String, hash: u32, atom_type: AtomType) -> Atom {
        // Maybe resize hash table
        if self.entries.len() >= self.hash_table.len() {
            self.resize_hash_table();
        }

        let bucket = (hash as usize) & (self.hash_table.len() - 1);

        let entry = AtomEntry {
            string: s,
            hash,
            hash_next: self.hash_table[bucket],
            ref_count: 1,
            atom_type,
        };

        let idx = if let Some(free_idx) = self.free_list.pop() {
            self.entries[free_idx as usize] = Some(entry);
            free_idx
        } else {
            let idx = self.entries.len() as u32;
            self.entries.push(Some(entry));
            idx
        };

        self.hash_table[bucket] = idx + 1;

        Atom::from_raw(idx)
    }

    fn remove(&mut self, atom: Atom) {
        let idx = atom.as_raw() as usize;
        let entry = match self.entries.get(idx).and_then(|e| e.as_ref()) {
            Some(e) => e,
            None => return,
        };

        let hash = entry.hash;
        let bucket = (hash as usize) & (self.hash_table.len() - 1);

        // Remove from hash chain
        let target = (idx as u32) + 1;
        let mut prev_slot: Option<usize> = None;
        let mut current = self.hash_table[bucket];

        while current != 0 {
            if current == target {
                let next = self.entries[idx].as_ref().map_or(0, |e| e.hash_next);
                match prev_slot {
                    Some(prev_idx) => {
                        if let Some(Some(prev_entry)) = self.entries.get_mut(prev_idx) {
                            prev_entry.hash_next = next;
                        }
                    }
                    None => {
                        self.hash_table[bucket] = next;
                    }
                }
                break;
            }
            let entry_idx = (current - 1) as usize;
            prev_slot = Some(entry_idx);
            current = self.entries[entry_idx].as_ref().map_or(0, |e| e.hash_next);
        }

        // Free the entry and add index to free list
        self.entries[idx] = None;
        self.free_list.push(idx as u32);
    }

    fn resize_hash_table(&mut self) {
        let new_size = self.hash_table.len() * 2;
        self.hash_table = vec![0; new_size];

        // Re-hash all entries
        for (idx, entry) in self.entries.iter_mut().enumerate() {
            if let Some(e) = entry {
                let bucket = (e.hash as usize) & (new_size - 1);
                e.hash_next = self.hash_table[bucket];
                self.hash_table[bucket] = (idx as u32) + 1;
            }
        }
    }
}

impl Default for AtomTable {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for AtomTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AtomTable")
            .field("count", &self.len())
            .field("hash_size", &self.hash_table.len())
            .field("free_slots", &self.free_list.len())
            .finish()
    }
}

/// FNV-1a hash for strings (same algorithm as QuickJS).
fn hash_string(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in s.as_bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_create_table_with_predefined_atoms() {
        let table = AtomTable::new();
        assert_eq!(table.get_str(ATOM_EMPTY_STRING), Some(""));
        assert!(ATOM_EMPTY_STRING.is_predefined());
    }

    #[test]
    fn test_should_intern_strings() {
        let mut table = AtomTable::new();
        let a1 = table.intern("hello");
        let a2 = table.intern("hello");
        assert_eq!(a1, a2);

        let a3 = table.intern("world");
        assert_ne!(a1, a3);

        assert_eq!(table.get_str(a1), Some("hello"));
        assert_eq!(table.get_str(a3), Some("world"));
    }

    #[test]
    fn test_should_free_atoms_when_ref_count_drops() {
        let mut table = AtomTable::new();
        let a = table.intern("temp");
        assert_eq!(table.get_str(a), Some("temp"));

        table.free(a);
        assert_eq!(table.get_str(a), None);
    }

    #[test]
    fn test_should_not_free_predefined_atoms() {
        let mut table = AtomTable::new();
        table.free(ATOM_EMPTY_STRING);
        assert_eq!(table.get_str(ATOM_EMPTY_STRING), Some(""));
    }

    #[test]
    fn test_should_handle_dup_and_free() {
        let mut table = AtomTable::new();
        let a = table.intern("shared");

        table.dup(a); // ref_count = 2
        table.free(a); // ref_count = 1
        assert_eq!(table.get_str(a), Some("shared"));

        table.free(a); // ref_count = 0, freed
        assert_eq!(table.get_str(a), None);
    }

    #[test]
    fn test_should_reuse_freed_slots() {
        let mut table = AtomTable::new();
        let a1 = table.intern("first");
        let idx1 = a1.as_raw();
        table.free(a1);

        let a2 = table.intern("second");
        assert_eq!(a2.as_raw(), idx1, "Should reuse the freed slot");
    }

    #[test]
    fn test_should_handle_many_atoms() {
        let mut table = AtomTable::new();
        let mut atoms = Vec::new();

        for i in 0..1000 {
            let s = format!("atom_{i}");
            atoms.push(table.intern(&s));
        }

        // Verify all atoms are distinct and retrievable
        for (i, &atom) in atoms.iter().enumerate() {
            let expected = format!("atom_{i}");
            assert_eq!(table.get_str(atom), Some(expected.as_str()));
        }

        // Verify deduplication still works
        let dup = table.intern("atom_500");
        assert_eq!(dup, atoms[500]);
    }

    #[test]
    fn test_should_handle_atom_types() {
        let mut table = AtomTable::new();
        let string_atom = table.intern_typed("foo", AtomType::String);
        let symbol_atom = table.intern_typed("foo", AtomType::Symbol);

        // Same string, different types = different atoms
        assert_ne!(string_atom, symbol_atom);
        assert_eq!(table.get_type(string_atom), Some(AtomType::String));
        assert_eq!(table.get_type(symbol_atom), Some(AtomType::Symbol));
    }

    #[test]
    fn test_should_hash_consistently() {
        let h1 = hash_string("hello");
        let h2 = hash_string("hello");
        assert_eq!(h1, h2);

        let h3 = hash_string("world");
        assert_ne!(h1, h3);
    }

    #[test]
    fn test_should_report_correct_count() {
        let mut table = AtomTable::new();
        assert_eq!(table.len(), 1); // predefined empty string

        table.intern("a");
        table.intern("b");
        assert_eq!(table.len(), 3);

        let c = table.intern("c");
        assert_eq!(table.len(), 4);

        table.free(c);
        assert_eq!(table.len(), 3);
    }
}
