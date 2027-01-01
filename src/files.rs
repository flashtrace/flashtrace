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
#[path = "../tests/common/mod.rs"]
mod common;

#[cfg(test)]
mod tests {
    use super::common::TempDirectory;
    use super::*;

    fn project(name: &str, files: &[&str]) -> TempDirectory {
        let project = TempDirectory::create(&format!("flashtrace-files-{name}"));
        for file in files {
            let file = project.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        project
    }

    // Match collected paths even when TMPDIR is relative.
    fn project_path(project: &TempDirectory) -> PathBuf {
        absolute_normalized(project.path()).unwrap()
    }

    fn text(path: PathBuf) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn collect_files_takes_a_single_file_verbatim() {
        // given
        let project = project("single", &["spec.md", "login.ts"]);
        let spec = text(project_path(&project).join("spec.md"));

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
        let project = project(
            "filter",
            &["spec.md", "login.ts", "README.md", "notes.txt", "Zebra.ts"],
        );
        let dir = project_path(&project);

        // when
        let collected = collect_files(&[text(dir.clone())]).unwrap();

        // then
        let expected =
            ["README.md", "Zebra.ts", "login.ts", "spec.md"].map(|file| text(dir.join(file)));
        assert_eq!(collected, expected);
    }

    #[test]
    fn collect_files_sorts_a_non_ascii_name_by_code_point() {
        // given
        // a locale collation would sort ø before z; ø has no decomposed form,
        // so no file system can normalise the name into another one
        let project = project("non-ascii", &["ø.ts", "z.ts"]);
        let dir = project_path(&project);

        // when
        let collected = collect_files(&[text(dir.clone())]).unwrap();

        // then
        let expected = ["z.ts", "ø.ts"].map(|file| text(dir.join(file)));
        assert_eq!(collected, expected);
    }

    #[test]
    fn collect_files_drops_a_file_without_an_extension() {
        // given
        let project = project("extensionless", &["LICENSE", "spec.md"]);
        let dir = project_path(&project);

        // when
        let collected = collect_files(&[text(dir.clone())]).unwrap();

        // then
        assert_eq!(collected, vec![text(dir.join("spec.md"))]);
    }

    #[test]
    fn collect_files_sorts_subdirectory_files_among_top_level_ones() {
        // given
        let project = project("subdirectory", &["z.ts", "sub/c.rs", "a.md"]);
        let dir = project_path(&project);

        // when
        let collected = collect_files(&[text(dir.clone())]).unwrap();

        // then
        let expected = [
            dir.join("a.md"),
            dir.join("sub").join("c.rs"),
            dir.join("z.ts"),
        ]
        .map(text);
        assert_eq!(collected, expected);
    }

    #[test]
    fn collected_paths_are_absolute_and_normalized() {
        // given
        let project = project("normalize", &["nested/spec.md"]);
        let dir = project_path(&project);
        let unnormalized = dir.join(".").join("nested").join("..").join("nested");

        // when
        let collected = collect_files(&[text(unnormalized)]).unwrap();

        // then
        assert_eq!(collected, vec![text(dir.join("nested").join("spec.md"))]);
    }
}
