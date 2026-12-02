//! Where Discovery searches: `--roots` > `[discovery] roots` > the home.
//!
//! Issue #23. The scope decides the *search* range and nothing else: `watch`
//! monitors exactly the `--path` directories it was given and searches this
//! scope for a candidate folder. An external volume is therefore searched only
//! when it is named (on the command line or in the configuration), and a
//! machine that names nothing searches the home directory exactly as before.

use std::path::PathBuf;

/// The directories one Discovery run searches.
///
/// Precedence: the CLI roots win over the configured roots, which win over the
/// platform default (the home directory). `--roots` is per invocation and the
/// configuration is persistent, so a run that names a scope never silently
/// widens to what the file says, and a run that names nothing keeps today's
/// answer.
pub fn resolve_scope(cli_roots: &[PathBuf], configured_roots: &[PathBuf]) -> Vec<PathBuf> {
    resolve_scope_with(cli_roots, configured_roots, || {
        crate::platform::macos::spotlight::default_roots()
    })
}

/// [`resolve_scope`] with an injectable default.
///
/// The fallback is a parameter for the same reason the search boundary is one:
/// the assertion "nothing configured means the home" must be able to name the
/// home it means, instead of reading (or writing) the developer's own.
pub fn resolve_scope_with<F>(
    cli_roots: &[PathBuf],
    configured_roots: &[PathBuf],
    default_scope: F,
) -> Vec<PathBuf>
where
    F: FnOnce() -> Vec<PathBuf>,
{
    if !cli_roots.is_empty() {
        return cli_roots.to_vec();
    }
    if !configured_roots.is_empty() {
        return configured_roots.to_vec();
    }
    default_scope()
}
