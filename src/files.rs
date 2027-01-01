/*
 * File collection uses ignore rules directly, without executing Git.
 */

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

use crate::errors::UsageError;
use crate::languages::grammar_of_file_with_extension;
use crate::parse_spec::SPEC_EXT;
use crate::paths::{absolute_normalized, extension_of};

pub fn collect_files(dirs: &[String]) -> Result<Vec<String>, UsageError> {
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
            .is_some_and(|name| name == ".git" || name == "node_modules")
        {
            continue;
        }
        let walker = WalkBuilder::new(&abs)
            .hidden(false)
            .require_git(false)
            .follow_links(false)
            .filter_entry(|entry| {
                entry.file_name() != ".git" && entry.file_name() != "node_modules"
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
            SPEC_EXT.contains(&ext.as_str()) || grammar_of_file_with_extension(file, &ext).is_some()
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
        let collected = collect_files(&[manifest.to_string()]).unwrap();

        // then
        assert_eq!(collected.len(), 1);
        assert!(collected[0].ends_with("spec.md"));
    }

    #[test]
    fn collect_files_rejects_a_missing_path() {
        // given
        let missing = "definitely-not-here-1234".to_string();

        // when
        let collected = collect_files(&[missing]);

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
        let collected = collect_files(&[example.to_string()]).unwrap();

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
        let collected = collect_files(&[example.to_string()]).unwrap();

        // then
        for file in &collected {
            assert!(Path::new(file).is_absolute(), "{file}");
            assert!(!file.contains("/./") && !file.contains("/../"), "{file}");
        }
    }
}
