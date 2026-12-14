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

    // A throwaway directory tree, removed again when the test ends.
    struct Project(PathBuf);

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn with_project(name: &str, files: &[&str]) -> Project {
        let process_id = std::process::id();
        let dir = std::env::temp_dir().join(format!("flashtrace-files-{name}-{process_id}"));
        let _ = std::fs::remove_dir_all(&dir);
        for file in files {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        Project(dir)
    }

    fn path_of(project: &Project, file: &str) -> String {
        project.0.join(file).to_string_lossy().into_owned()
    }

    #[test]
    fn collect_files_takes_a_single_file_verbatim() {
        // given
        let project = with_project("single", &["spec.md", "login.ts"]);
        let spec = path_of(&project, "spec.md");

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
        // README.md is a spec file like any other Markdown; notes.txt is
        // neither spec nor code. Code-point order puts uppercase first.
        let project = with_project(
            "filter",
            &["spec.md", "login.ts", "README.md", "notes.txt", "Zebra.ts"],
        );

        // when
        let collected = collect_files(&[path_of(&project, "")]).unwrap();

        // then
        let expected: Vec<String> = ["README.md", "Zebra.ts", "login.ts", "spec.md"]
            .iter()
            .map(|file| path_of(&project, file))
            .collect();
        assert_eq!(collected, expected);
    }

    #[test]
    fn collected_paths_are_absolute_and_normalized() {
        // given
        let project = with_project("normalize", &["nested/spec.md"]);
        let unnormalized = path_of(&project, "./nested/../nested");

        // when
        let collected = collect_files(&[unnormalized]).unwrap();

        // then
        assert_eq!(collected, vec![path_of(&project, "nested/spec.md")]);
        assert!(Path::new(&collected[0]).is_absolute());
    }
}
