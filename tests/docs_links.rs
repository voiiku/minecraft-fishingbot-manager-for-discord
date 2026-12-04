//! Integration tests for internal links in `docs/` and root Markdown files.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Marker for files excluded from validation.
const SKIP_MARKER: &str = "<!-- docs-links: skip -->";

/// Returns the repository root.
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Collects Markdown files from the repository root and `docs/`.
fn markdown_files() -> Vec<PathBuf> {
    let root = repo_root();
    let mut files: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap_or_else(|error| {
            panic!("failed to read repository root {}: {error}", root.display())
        })
        .map(|entry| entry.expect("failed to read repository root entry"))
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "md"))
        .collect();

    collect_markdown(&root.join("docs"), &mut files);
    // Resolve relative links in symlink targets from the target's location.
    files.retain(|path| !is_symlink(path));
    files.sort();

    files
}

/// Returns whether a path is a symlink.
fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Recursively collects Markdown, failing immediately on read errors.
fn collect_markdown(dir: &Path, files: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|error| {
        panic!(
            "failed to read Markdown directory {}: {error}",
            dir.display()
        )
    });

    for entry in entries {
        let entry = entry.unwrap_or_else(|error| {
            panic!(
                "failed to read an entry in Markdown directory {}: {error}",
                dir.display()
            )
        });
        let path = entry.path();
        if path.is_dir() {
            collect_markdown(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            files.push(path);
        }
    }
}

/// Returns checked lines with line numbers, excluding code blocks and skipped files.
fn checked_lines(markdown: &str) -> Vec<(usize, &str)> {
    if markdown
        .lines()
        .take(20)
        .any(|line| line.contains(SKIP_MARKER))
    {
        return Vec::new();
    }

    let mut lines = Vec::new();
    let mut in_code_block = false;
    for (index, line) in markdown.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }
        if !in_code_block {
            lines.push((index + 1, line));
        }
    }

    lines
}

/// Returns a Markdown file's heading anchors, excluding fenced code blocks.
fn heading_anchors(markdown: &str) -> BTreeSet<String> {
    checked_lines(markdown)
        .into_iter()
        .filter_map(|(_, line)| {
            let heading = line.trim_start();
            let marker_len = heading
                .chars()
                .take_while(|character| *character == '#')
                .count();

            // ATX headings have at most six # characters followed by whitespace.
            if marker_len == 0 || marker_len > 6 {
                return None;
            }
            let remainder = &heading[marker_len..];
            if remainder
                .chars()
                .next()
                .is_some_and(|character| !character.is_whitespace())
            {
                return None;
            }

            Some(anchor_slug(
                remainder.trim().trim_end_matches('#').trim_end(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `#` in code examples must not become a document heading anchor.
    #[test]
    fn headings_inside_fenced_code_blocks_are_ignored() {
        let anchors = heading_anchors("# Real heading\n\n```markdown\n# Example only\n```\n");

        assert!(anchors.contains("real-heading"));
        assert!(!anchors.contains("example-only"));
    }

    /// Only valid CommonMark ATX headings produce anchors.
    #[test]
    fn only_valid_atx_heading_markers_produce_anchors() {
        let anchors =
            heading_anchors("# Valid\n### Also valid ###\n#not-a-heading\n####### Too deep\n");

        assert!(anchors.contains("valid"));
        assert!(anchors.contains("also-valid"));
        assert!(!anchors.contains("not-a-heading"));
        assert!(!anchors.contains("too-deep"));
    }

    #[test]
    fn repository_root_links_resolve_from_any_document() {
        let root = repo_root();
        let expected = root.join("LICENSE");

        for document in [root.join("README.md"), root.join("docs/index.md")] {
            assert_eq!(resolve_link_path(&root, &document, "/LICENSE"), expected);
        }
        assert!(expected.is_file());
        assert!(
            !resolve_link_path(&root, &root.join("README.md"), "/LICENSE/nonexistent").exists()
        );
    }
    #[test]
    fn relative_links_and_fragment_only_links_use_document_location() {
        let root = repo_root();
        let document = root.join("docs/index.md");

        assert_eq!(
            resolve_link_path(&root, &document, "../LICENSE"),
            root.join("docs/../LICENSE")
        );
        assert_eq!(resolve_link_path(&root, &document, ""), document);
    }

    #[test]
    fn repository_root_links_can_target_heading_anchors() {
        let root = repo_root();
        let document = root.join("docs/index.md");
        let target_path = resolve_link_path(&root, &document, "/README.md");
        let markdown = fs::read_to_string(target_path).expect("read root README");
        let anchors = heading_anchors(&markdown);

        assert!(anchors.contains("1-project-overview"));
        assert!(!anchors.contains("nonexistent-heading"));
    }
}

/// Converts a heading to a GitHub-style anchor.
fn anchor_slug(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == ' ')
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

/// Extracts inline link targets of the form `[text](target)`.
fn link_targets(line: &str) -> Vec<&str> {
    let mut targets = Vec::new();
    let mut rest = line;

    while let Some(open) = rest.find("](") {
        let after_open = &rest[open + 2..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        let target = &after_open[..close];
        // Images and regular links use the same target resolution.
        targets.push(target);
        rest = &after_open[close + 1..];
    }

    targets
}

/// Resolves root-relative, document-relative, and empty link paths.
fn resolve_link_path(root: &Path, document: &Path, file_part: &str) -> PathBuf {
    if file_part.is_empty() {
        document.to_path_buf()
    } else if file_part.starts_with('/') {
        root.join(file_part.trim_start_matches('/'))
    } else {
        document
            .parent()
            .expect("document must have a parent directory")
            .join(file_part)
    }
}

/// Displays a path relative to the repository root for diagnostics.
fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

/// Every link to a repository file must resolve to an existing target.
#[test]
fn every_doc_link_points_at_an_existing_file() {
    let root = repo_root();
    let mut problems = Vec::new();

    for path in markdown_files() {
        let markdown = fs::read_to_string(&path).expect("read Markdown");
        for (line_no, line) in checked_lines(&markdown) {
            for target in link_targets(line) {
                // Skip external, email, and anchor-only links.
                if target.starts_with("http")
                    || target.starts_with("mailto")
                    || target.starts_with('#')
                {
                    continue;
                }

                let file_part = target.split('#').next().unwrap_or_default();
                if file_part.is_empty() {
                    continue;
                }

                if !resolve_link_path(&root, &path, file_part).exists() {
                    problems.push(format!(
                        "{}:{} -> {} (target file does not exist)",
                        relative(&path, &root),
                        line_no,
                        target
                    ));
                }
            }
        }
    }

    assert!(
        problems.is_empty(),
        "Broken internal links:\n{}",
        problems.join("\n")
    );
}

/// Every link anchor must match a heading in its target file.
#[test]
fn every_doc_anchor_matches_a_heading() {
    let root = repo_root();
    let mut problems = Vec::new();

    for path in markdown_files() {
        let markdown = fs::read_to_string(&path).expect("read Markdown");
        for (line_no, line) in checked_lines(&markdown) {
            for target in link_targets(line) {
                if target.starts_with("http") || target.starts_with("mailto") {
                    continue;
                }

                let Some((file_part, anchor)) = target.split_once('#') else {
                    continue;
                };
                if anchor.is_empty() {
                    continue;
                }

                let target_path = resolve_link_path(&root, &path, file_part);
                let Ok(target_markdown) = fs::read_to_string(&target_path) else {
                    continue; // The preceding test reports missing target files.
                };

                if !heading_anchors(&target_markdown).contains(anchor) {
                    problems.push(format!(
                        "{}:{} -> {} (anchor does not match any heading)",
                        relative(&path, &root),
                        line_no,
                        target
                    ));
                }
            }
        }
    }

    assert!(
        problems.is_empty(),
        "Documentation anchors do not match headings:\n{}",
        problems.join("\n")
    );
}

/// Checks complete repository source paths, skipping globs and external crates.
#[test]
fn every_source_path_mentioned_in_docs_exists() {
    let root = repo_root();
    let mut problems = Vec::new();

    for path in markdown_files() {
        let markdown = fs::read_to_string(&path).expect("read Markdown");

        for (line_no, line) in checked_lines(&markdown) {
            for quoted in line.split('`').skip(1).step_by(2) {
                let candidate = quoted.trim();
                if !candidate.starts_with("src/") || !candidate.ends_with(".rs") {
                    continue;
                }
                if candidate.contains('*')
                    || candidate.contains('{')
                    || candidate.contains("…")
                    || candidate.contains("..")
                {
                    continue;
                }

                // Do not validate source paths from external crates.
                let Some(parent) = Path::new(candidate).parent() else {
                    continue;
                };
                if !root.join(parent).is_dir() {
                    continue;
                }

                if !root.join(candidate).exists() {
                    problems.push(format!(
                        "{}:{} -> {} (source path does not exist)",
                        relative(&path, &root),
                        line_no,
                        candidate
                    ));
                }
            }
        }
    }

    assert!(
        problems.is_empty(),
        "Source paths mentioned in documentation do not exist:\n{}",
        problems.join("\n")
    );
}
