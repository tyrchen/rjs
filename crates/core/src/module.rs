//! ES Module system for rjs.
//!
//! Provides the [`ModuleDef`] type representing a compiled ES module with its
//! import and export entries, a [`ModuleLoader`] trait for resolving and loading
//! module source code, and a default [`FsModuleLoader`] for filesystem-based
//! loading.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::{Atom, JsError, JsValue};

/// Module loading status.
///
/// Tracks the lifecycle of a module through linking and evaluation phases
/// as specified by the ECMAScript module loading algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModuleStatus {
    /// Module has been parsed but not yet linked.
    Unlinked,
    /// Module is currently being linked (cycle detection).
    Linking,
    /// Module has been linked but not yet evaluated.
    Linked,
    /// Module is currently being evaluated.
    Evaluating,
    /// Module has been successfully evaluated.
    Evaluated,
    /// Module evaluation resulted in an error.
    Error,
}

/// An import entry in a module.
///
/// Represents a single binding imported from another module,
/// corresponding to an `import` declaration in the source.
///
/// # Examples
///
/// ```
/// use rjs_core::module::{ImportEntry, ImportName};
/// use rjs_core::Atom;
///
/// let entry = ImportEntry {
///     module_request: "./utils.js".into(),
///     import_name: ImportName::Named(Atom::from_raw(1)),
///     local_name: Atom::from_raw(2),
/// };
/// assert_eq!(entry.module_request, "./utils.js");
/// ```
#[derive(Debug, Clone)]
pub struct ImportEntry {
    /// The module specifier string (e.g., `"./utils.js"`).
    pub module_request: String,
    /// What is being imported from the remote module.
    pub import_name: ImportName,
    /// The local binding name in this module.
    pub local_name: Atom,
}

/// Identifies what is being imported from a module.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ImportName {
    /// The default export (`import x from 'mod'`).
    Default,
    /// A named export (`import { x } from 'mod'`).
    Named(Atom),
    /// The entire module namespace (`import * as ns from 'mod'`).
    Namespace,
}

/// An export entry in a module.
///
/// Represents a single binding exported from this module,
/// corresponding to an `export` declaration in the source.
///
/// # Examples
///
/// ```
/// use rjs_core::module::{ExportEntry, ExportName};
/// use rjs_core::Atom;
///
/// let entry = ExportEntry {
///     export_name: ExportName::Named(Atom::from_raw(1)),
///     local_name: Some(Atom::from_raw(1)),
///     module_request: None,
///     import_name: None,
/// };
/// assert!(entry.module_request.is_none());
/// ```
#[derive(Debug, Clone)]
pub struct ExportEntry {
    /// The name under which this binding is exported.
    pub export_name: ExportName,
    /// The local variable name, if this is a direct export.
    pub local_name: Option<Atom>,
    /// The source module, if this is a re-export.
    pub module_request: Option<String>,
    /// The import name from the source module, if this is a re-export.
    pub import_name: Option<ImportName>,
}

/// The exported name of a binding.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ExportName {
    /// A named export (`export { x }`).
    Named(Atom),
    /// The default export (`export default expr`).
    Default,
}

/// A compiled ES module.
///
/// Holds the import/export declarations, evaluation status, and the resolved
/// namespace bindings for a single module.
///
/// # Examples
///
/// ```
/// use rjs_core::module::ModuleDef;
/// use rjs_core::JsValue;
///
/// let mut m = ModuleDef::new("main.js".into());
/// m.set_export("x".into(), JsValue::new_int(42));
/// assert_eq!(m.get_export("x").and_then(|v| v.as_int()), Some(42));
/// ```
#[derive(Debug)]
pub struct ModuleDef {
    /// The module name or resolved path.
    pub name: String,
    /// Current loading/evaluation status.
    pub status: ModuleStatus,
    /// Import declarations from this module's source.
    pub imports: Vec<ImportEntry>,
    /// Export declarations from this module's source.
    pub exports: Vec<ExportEntry>,
    /// Resolved namespace: exported name -> value.
    pub namespace: HashMap<String, JsValue>,
    /// Whether this module uses top-level await.
    pub has_tla: bool,
}

impl ModuleDef {
    /// Create a new module definition with the given name.
    ///
    /// The module starts in [`ModuleStatus::Unlinked`] status with empty
    /// import/export lists and namespace.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::module::{ModuleDef, ModuleStatus};
    ///
    /// let m = ModuleDef::new("app.js".into());
    /// assert_eq!(m.status, ModuleStatus::Unlinked);
    /// assert!(m.imports.is_empty());
    /// ```
    pub fn new(name: String) -> Self {
        Self {
            name,
            status: ModuleStatus::Unlinked,
            imports: Vec::new(),
            exports: Vec::new(),
            namespace: HashMap::new(),
            has_tla: false,
        }
    }

    /// Add an import declaration to this module.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::module::{ModuleDef, ImportEntry, ImportName};
    /// use rjs_core::Atom;
    ///
    /// let mut m = ModuleDef::new("app.js".into());
    /// m.add_import(ImportEntry {
    ///     module_request: "./lib.js".into(),
    ///     import_name: ImportName::Default,
    ///     local_name: Atom::from_raw(1),
    /// });
    /// assert_eq!(m.imports.len(), 1);
    /// ```
    pub fn add_import(&mut self, entry: ImportEntry) {
        self.imports.push(entry);
    }

    /// Add an export declaration to this module.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::module::{ModuleDef, ExportEntry, ExportName};
    /// use rjs_core::Atom;
    ///
    /// let mut m = ModuleDef::new("lib.js".into());
    /// m.add_export(ExportEntry {
    ///     export_name: ExportName::Named(Atom::from_raw(1)),
    ///     local_name: Some(Atom::from_raw(1)),
    ///     module_request: None,
    ///     import_name: None,
    /// });
    /// assert_eq!(m.exports.len(), 1);
    /// ```
    pub fn add_export(&mut self, entry: ExportEntry) {
        self.exports.push(entry);
    }

    /// Get an exported value by name.
    ///
    /// Returns `None` if the name is not in the namespace.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::module::ModuleDef;
    /// use rjs_core::JsValue;
    ///
    /// let mut m = ModuleDef::new("lib.js".into());
    /// m.set_export("foo".into(), JsValue::new_int(10));
    /// assert_eq!(m.get_export("foo").and_then(|v| v.as_int()), Some(10));
    /// assert!(m.get_export("bar").is_none());
    /// ```
    pub fn get_export(&self, name: &str) -> Option<&JsValue> {
        self.namespace.get(name)
    }

    /// Set an exported value in the namespace.
    ///
    /// If the name already exists, it is overwritten.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::module::ModuleDef;
    /// use rjs_core::JsValue;
    ///
    /// let mut m = ModuleDef::new("lib.js".into());
    /// m.set_export("x".into(), JsValue::new_int(1));
    /// m.set_export("x".into(), JsValue::new_int(2));
    /// assert_eq!(m.get_export("x").and_then(|v| v.as_int()), Some(2));
    /// ```
    pub fn set_export(&mut self, name: String, value: JsValue) {
        self.namespace.insert(name, value);
    }
}

/// Module loader trait for resolving and loading modules.
///
/// Implementations handle the mapping from module specifiers (as written in
/// `import` statements) to resolved paths and source code.
pub trait ModuleLoader: std::fmt::Debug {
    /// Resolve a module specifier relative to a referrer.
    ///
    /// Returns the canonical resolved path for the module.
    ///
    /// # Errors
    ///
    /// Returns `JsError` if the specifier cannot be resolved.
    fn resolve(&self, specifier: &str, referrer: &str) -> Result<String, JsError>;

    /// Load a module's source code by its resolved path.
    ///
    /// # Errors
    ///
    /// Returns `JsError` if the source cannot be read.
    fn load(&self, resolved: &str) -> Result<String, JsError>;
}

/// Default filesystem-based module loader.
///
/// Resolves relative module specifiers against a base path and reads
/// source files from disk.
///
/// # Examples
///
/// ```
/// use rjs_core::module::{FsModuleLoader, ModuleLoader};
///
/// let loader = FsModuleLoader::new("/project/src".into());
/// let resolved = loader.resolve("./utils.js", "/project/src/main.js");
/// assert!(resolved.is_ok());
/// ```
#[derive(Debug)]
pub struct FsModuleLoader {
    /// The root path for resolving bare specifiers.
    base_path: String,
}

impl FsModuleLoader {
    /// Create a new filesystem module loader with the given base path.
    ///
    /// # Examples
    ///
    /// ```
    /// use rjs_core::module::FsModuleLoader;
    ///
    /// let loader = FsModuleLoader::new("/project".into());
    /// ```
    pub fn new(base_path: String) -> Self {
        Self { base_path }
    }
}

impl ModuleLoader for FsModuleLoader {
    fn resolve(&self, specifier: &str, referrer: &str) -> Result<String, JsError> {
        if specifier.starts_with("./") || specifier.starts_with("../") {
            // Relative import: resolve against the referrer's directory
            let referrer_path = Path::new(referrer);
            let referrer_dir = referrer_path.parent().unwrap_or(Path::new("."));
            let resolved = referrer_dir.join(specifier);
            normalize_path(&resolved)
        } else if specifier.starts_with('/') {
            // Absolute path
            normalize_path(Path::new(specifier))
        } else {
            // Bare specifier: resolve relative to base_path
            let resolved = PathBuf::from(&self.base_path).join(specifier);
            normalize_path(&resolved)
        }
    }

    #[allow(clippy::disallowed_methods)] // Sync file I/O is intentional here; module loading is not async.
    fn load(&self, resolved: &str) -> Result<String, JsError> {
        std::fs::read_to_string(resolved)
            .map_err(|e| JsError::Syntax(format!("failed to load module '{resolved}': {e}")))
    }
}

/// Normalize a path by resolving `.` and `..` components without
/// requiring the path to exist on disk.
fn normalize_path(path: &Path) -> Result<String, JsError> {
    let mut components = Vec::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if components.is_empty() {
                    return Err(JsError::Syntax("module path escapes root directory".into()));
                }
                components.pop();
            }
            other => components.push(other),
        }
    }
    let result: PathBuf = components.into_iter().collect();
    result
        .to_str()
        .map(String::from)
        .ok_or_else(|| JsError::Syntax("module path contains invalid UTF-8".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_create_module_def() {
        let m = ModuleDef::new("test.js".into());
        assert_eq!(m.name, "test.js");
        assert_eq!(m.status, ModuleStatus::Unlinked);
        assert!(m.imports.is_empty());
        assert!(m.exports.is_empty());
        assert!(m.namespace.is_empty());
        assert!(!m.has_tla);
    }

    #[test]
    fn test_should_add_import_entry() {
        let mut m = ModuleDef::new("app.js".into());
        m.add_import(ImportEntry {
            module_request: "./lib.js".into(),
            import_name: ImportName::Default,
            local_name: Atom::from_raw(1),
        });
        assert_eq!(m.imports.len(), 1);
        assert_eq!(m.imports[0].module_request, "./lib.js");
    }

    #[test]
    fn test_should_add_export_entry() {
        let mut m = ModuleDef::new("lib.js".into());
        m.add_export(ExportEntry {
            export_name: ExportName::Named(Atom::from_raw(1)),
            local_name: Some(Atom::from_raw(1)),
            module_request: None,
            import_name: None,
        });
        assert_eq!(m.exports.len(), 1);
    }

    #[test]
    fn test_should_get_and_set_export_values() {
        let mut m = ModuleDef::new("lib.js".into());
        assert!(m.get_export("x").is_none());

        m.set_export("x".into(), JsValue::new_int(42));
        assert_eq!(m.get_export("x").and_then(|v| v.as_int()), Some(42));

        m.set_export("x".into(), JsValue::new_int(100));
        assert_eq!(m.get_export("x").and_then(|v| v.as_int()), Some(100));
    }

    #[test]
    fn test_should_resolve_relative_specifier() {
        let loader = FsModuleLoader::new("/project".into());
        let resolved = loader
            .resolve("./utils.js", "/project/src/main.js")
            .unwrap_or_else(|e| panic!("resolve failed: {e}"));
        assert!(resolved.ends_with("utils.js"));
        assert!(resolved.contains("src"));
    }

    #[test]
    fn test_should_resolve_parent_specifier() {
        let loader = FsModuleLoader::new("/project".into());
        let resolved = loader
            .resolve("../lib.js", "/project/src/main.js")
            .unwrap_or_else(|e| panic!("resolve failed: {e}"));
        assert!(resolved.ends_with("lib.js"));
        assert!(!resolved.contains("src"));
    }

    #[test]
    fn test_should_resolve_bare_specifier() {
        let loader = FsModuleLoader::new("/project/node_modules".into());
        let resolved = loader
            .resolve("lodash/index.js", "/project/src/main.js")
            .unwrap_or_else(|e| panic!("resolve failed: {e}"));
        assert!(resolved.contains("node_modules"));
        assert!(resolved.contains("lodash"));
    }

    #[test]
    fn test_should_resolve_absolute_specifier() {
        let loader = FsModuleLoader::new("/project".into());
        let resolved = loader
            .resolve("/absolute/path.js", "/project/src/main.js")
            .unwrap_or_else(|e| panic!("resolve failed: {e}"));
        assert!(resolved.contains("absolute"));
    }

    #[test]
    fn test_should_fail_loading_nonexistent_module() {
        let loader = FsModuleLoader::new("/project".into());
        let result = loader.load("/nonexistent/path/module.js");
        assert!(result.is_err());
    }

    #[test]
    fn test_should_have_correct_module_status_values() {
        assert_ne!(ModuleStatus::Unlinked, ModuleStatus::Linked);
        assert_ne!(ModuleStatus::Evaluating, ModuleStatus::Evaluated);
        assert_eq!(ModuleStatus::Error, ModuleStatus::Error);
    }

    #[test]
    fn test_should_debug_format_module_def() {
        let m = ModuleDef::new("test.js".into());
        let dbg = format!("{m:?}");
        assert!(dbg.contains("ModuleDef"));
        assert!(dbg.contains("test.js"));
    }

    #[test]
    fn test_should_debug_format_import_name_variants() {
        let default = ImportName::Default;
        let named = ImportName::Named(Atom::from_raw(1));
        let namespace = ImportName::Namespace;
        assert!(format!("{default:?}").contains("Default"));
        assert!(format!("{named:?}").contains("Named"));
        assert!(format!("{namespace:?}").contains("Namespace"));
    }

    #[test]
    fn test_should_debug_format_export_name_variants() {
        let named = ExportName::Named(Atom::from_raw(1));
        let default = ExportName::Default;
        assert!(format!("{named:?}").contains("Named"));
        assert!(format!("{default:?}").contains("Default"));
    }

    #[test]
    fn test_should_add_multiple_imports_and_exports() {
        let mut m = ModuleDef::new("big.js".into());
        for i in 0..5 {
            m.add_import(ImportEntry {
                module_request: format!("./mod{i}.js"),
                import_name: ImportName::Named(Atom::from_raw(i)),
                local_name: Atom::from_raw(i + 100),
            });
            m.add_export(ExportEntry {
                export_name: ExportName::Named(Atom::from_raw(i + 200)),
                local_name: Some(Atom::from_raw(i + 100)),
                module_request: None,
                import_name: None,
            });
        }
        assert_eq!(m.imports.len(), 5);
        assert_eq!(m.exports.len(), 5);
    }
}
