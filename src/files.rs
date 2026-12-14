/*
 * File collection uses ignore rules directly, without executing Git.
 */

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

use crate::errors::UsageError;
use crate::languages::CODE_EXT;
use crate::parse_spec::SPEC_EXT;
use crate::paths::{absolute_normalized, extension_of};

// Git metadata is never content, so no option brings it into a scan.
const GIT_METADATA_DIRECTORY: &str = ".git";

// Directories that hold content of no interest to a trace and are large enough
// to slow a scan noticeably. They are skipped by name at any depth, including
// as a scan root, unless the caller turns the default ignores off.
const DEFAULT_IGNORED_DIRECTORIES: &[&str] = &["node_modules"];

fn is_excluded_directory(name: &std::ffi::OsStr, apply_default_ignores: bool) -> bool {
    name == GIT_METADATA_DIRECTORY
        || (apply_default_ignores
            && DEFAULT_IGNORED_DIRECTORIES
                .iter()
                .any(|directory| name == *directory))
}

pub fn collect_files(
    dirs: &[String],
    apply_default_ignores: bool,
) -> Result<Vec<String>, UsageError> {
    let mut files: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut add = |file: PathBuf| {
        let file = file.to_string_lossy().into_owned();
        if seen.insert(file.clone()) {
            files.push(file);
        }
    };
    for dir in dirs {
        let abs = absolute_normalized(Path::new(dir))
            .map_err(|error| UsageError(format!("cannot resolve {dir}: {error}")))?;
        let Ok(stats) = std::fs::metadata(&abs) else {
            return Err(UsageError(format!("input path does not exist: {dir}")));
        };
        if stats.is_file() {
            add(abs);
            continue;
        }
        if abs
            .file_name()
            .is_some_and(|name| is_excluded_directory(name, apply_default_ignores))
        {
            continue;
        }
        let walker = WalkBuilder::new(&abs)
            .hidden(false)
            .require_git(false)
            .follow_links(false)
            .filter_entry(move |entry| {
                !is_excluded_directory(entry.file_name(), apply_default_ignores)
            })
            .build();
        // Preserve silent traversal failures for now; general diagnostics are
        // a separate change. Explicit file arguments bypass the walker above.
        for entry in walker.flatten() {
            if entry.file_type().is_some_and(|kind| kind.is_file()) {
                add(entry.into_path());
            }
        }
    }
    let mut collected: Vec<String> = files
        .into_iter()
        .filter(|file| {
            let ext = extension_of(file);
            SPEC_EXT.contains(&ext.as_str()) || CODE_EXT.contains(&ext.as_str())
        })
        .collect();
    // code-point order, locale-independent
    collected.sort();
    Ok(collected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_files_takes_a_single_file_verbatim() {
        // given
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/basic/spec.md");

        // when
        let collected = collect_files(&[manifest.to_string()], true).unwrap();

        // then
        assert_eq!(collected.len(), 1);
        assert!(collected[0].ends_with("spec.md"));
    }

    #[test]
    fn collect_files_rejects_a_missing_path() {
        // given
        let missing = "definitely-not-here-1234".to_string();

        // when
        let collected = collect_files(&[missing], true);

        // then
        assert!(
            collected
                .unwrap_err()
                .0
                .contains("input path does not exist")
        );
    }

    #[test]
    fn collect_files_filters_to_known_extensions_and_sorts_in_code_point_order() {
        // given
        // examples/basic holds spec.md, login.ts and a README the filter drops
        let example = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/basic");

        // when
        let collected = collect_files(&[example.to_string()], true).unwrap();

        // then
        let names: Vec<&str> = collected
            .iter()
            .map(|file| file.rsplit(['/', '\\']).next().unwrap())
            .collect();
        assert!(names.contains(&"spec.md"));
        assert!(names.contains(&"login.ts"));
        let mut sorted = collected.clone();
        sorted.sort();
        assert_eq!(collected, sorted);
    }

    #[test]
    fn collected_paths_are_absolute_and_normalized() {
        // given
        let example = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/./basic");

        // when
        let collected = collect_files(&[example.to_string()], true).unwrap();

        // then
        for file in &collected {
            assert!(Path::new(file).is_absolute(), "{file}");
            assert!(!file.contains("/./") && !file.contains("/../"), "{file}");
        }
    }

    #[test]
    fn default_ignored_directories_are_excluded_while_the_default_ignores_apply() {
        for directory in DEFAULT_IGNORED_DIRECTORIES {
            // when
            let excluded = is_excluded_directory(std::ffi::OsStr::new(directory), true);

            // then
            assert!(excluded, "{directory}");
        }
    }

    #[test]
    fn default_ignored_directories_are_included_when_the_default_ignores_are_off() {
        for directory in DEFAULT_IGNORED_DIRECTORIES {
            // when
            let excluded = is_excluded_directory(std::ffi::OsStr::new(directory), false);

            // then
            assert!(!excluded, "{directory}");
        }
    }

    #[test]
    fn git_metadata_is_excluded_whether_or_not_the_default_ignores_apply() {
        // given
        let metadata = std::ffi::OsStr::new(GIT_METADATA_DIRECTORY);

        for apply_default_ignores in [true, false] {
            // when
            let excluded = is_excluded_directory(metadata, apply_default_ignores);

            // then
            assert!(excluded, "{apply_default_ignores}");
        }
    }

    #[test]
    fn an_ordinary_directory_is_not_excluded() {
        // given
        let directory = std::ffi::OsStr::new("src");

        // when
        let excluded = is_excluded_directory(directory, true);

        // then
        assert!(!excluded);
    }
}
