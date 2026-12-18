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

    // Empty files under a fresh temp directory, removed when the test ends.
    struct Project(PathBuf);

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn project(name: &str, files: &[&str]) -> Project {
        let dir =
            std::env::temp_dir().join(format!("flashtrace-files-{name}-{}", std::process::id()));
        for file in files {
            std::fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
            std::fs::write(dir.join(file), "").unwrap();
        }
        Project(dir)
    }

    fn text(path: PathBuf) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn collect_files_takes_a_single_file_verbatim() {
        // given
        let project = project("single", &["spec.md", "login.ts"]);
        let spec = text(project.0.join("spec.md"));

        // when
        let collected = collect_files(std::slice::from_ref(&spec)).unwrap();

        // then
        assert_eq!(collected, vec![spec]);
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
        // README.md is a spec like any Markdown; notes.txt is neither spec nor code
        let Project(dir) = &project(
            "filter",
            &["spec.md", "login.ts", "README.md", "notes.txt", "Zebra.ts"],
        );

        // when
        let collected = collect_files(&[text(dir.clone())]).unwrap();

        // then
        let expected =
            ["README.md", "Zebra.ts", "login.ts", "spec.md"].map(|file| text(dir.join(file)));
        assert_eq!(collected, expected);
    }

    #[test]
    fn collected_paths_are_absolute_and_normalized() {
        // given
        let Project(dir) = &project("normalize", &["nested/spec.md"]);
        let unnormalized = dir.join(".").join("nested").join("..").join("nested");

        // when
        let collected = collect_files(&[text(unnormalized)]).unwrap();

        // then
        assert_eq!(collected, vec![text(dir.join("nested").join("spec.md"))]);
    }
}
