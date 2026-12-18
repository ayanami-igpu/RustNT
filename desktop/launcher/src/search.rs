//! Fuzzy matching, a bounded file index and combined search.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;

use crate::entry::AppEntry;

/// Scores how well `candidate` matches `query`, or `None` when it does not
/// match at all. Matching ignores case. Higher is better:
///
/// | Match | Score |
/// |---|---|
/// | identical | 1000 |
/// | candidate starts with the query | 700..=800 |
/// | a word inside the candidate starts with the query | 500..=600 |
/// | the query is a substring | 300..=400 |
/// | the query's letters appear in order (subsequence) | 50..=200 |
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<u32> {
    let query: Vec<char> = query.trim().chars().flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return None;
    }
    let candidate: Vec<char> = candidate.chars().flat_map(char::to_lowercase).collect();

    if candidate == query {
        return Some(1000);
    }
    if candidate.starts_with(&query) {
        return Some(800 - (candidate.len() - query.len()).min(100) as u32);
    }
    for index in 1..candidate.len() {
        if !candidate[index - 1].is_alphanumeric() && candidate[index..].starts_with(&query) {
            return Some(600 - index.min(100) as u32);
        }
    }
    if let Some(position) = candidate
        .windows(query.len())
        .position(|window| window == query.as_slice())
    {
        return Some(400 - position.min(100) as u32);
    }

    let mut matched = 0;
    let mut first = None;
    let mut last = 0;
    for (index, ch) in candidate.iter().enumerate() {
        if matched < query.len() && *ch == query[matched] {
            first.get_or_insert(index);
            last = index;
            matched += 1;
        }
    }
    let first = first?;
    if matched < query.len() {
        return None;
    }
    let gaps = (last - first + 1) - query.len();
    Some(200 - gaps.min(150) as u32)
}

/// A file or directory in the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// File name.
    pub name: String,
    /// Full path.
    pub path: PathBuf,
    /// Whether this is a directory.
    pub is_dir: bool,
}

/// A bounded in-memory index of file names.
///
/// Building walks the given roots breadth-first, skips hidden entries
/// (names starting with a dot) and symbolic links, and stops at the depth and
/// entry limits, so memory use and time are bounded on huge trees.
#[derive(Debug, Clone, Default)]
pub struct FileIndex {
    entries: Vec<FileEntry>,
}

impl FileIndex {
    /// Indexes `roots`. Roots themselves are depth 0; their children are
    /// depth 1. Unreadable directories are skipped.
    pub fn build(roots: &[PathBuf], max_depth: usize, max_entries: usize) -> Self {
        let mut entries = Vec::new();
        let mut queue: VecDeque<(PathBuf, usize)> =
            roots.iter().cloned().map(|root| (root, 0)).collect();

        while let Some((dir, depth)) = queue.pop_front() {
            if depth >= max_depth || entries.len() >= max_entries {
                continue;
            }
            let Ok(read_dir) = fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<_> = read_dir.flatten().collect();
            children.sort_by_key(|child| child.file_name());

            for child in children {
                if entries.len() >= max_entries {
                    break;
                }
                let Ok(file_type) = child.file_type() else {
                    continue;
                };
                let name = child.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || file_type.is_symlink() {
                    continue;
                }
                let path = child.path();
                if file_type.is_dir() {
                    queue.push_back((path.clone(), depth + 1));
                }
                entries.push(FileEntry {
                    name,
                    path,
                    is_dir: file_type.is_dir(),
                });
            }
        }
        Self { entries }
    }

    /// Number of indexed entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true if nothing is indexed.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// All entries in discovery order.
    pub fn entries(&self) -> &[FileEntry] {
        &self.entries
    }
}

/// What a search hit refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HitKind {
    /// An application; `target` is its desktop entry id.
    App,
    /// A file or directory; `target` is its path.
    File,
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// Application or file.
    pub kind: HitKind,
    /// Main text.
    pub title: String,
    /// Secondary text: the description of an application or the parent path.
    pub detail: String,
    /// Match quality; higher is better.
    pub score: u32,
    /// Application id or file path.
    pub target: String,
}

/// Searches applications and files together.
#[derive(Debug, Clone, Default)]
pub struct SearchIndex {
    apps: Vec<AppEntry>,
    files: FileIndex,
}

impl SearchIndex {
    /// Creates an index over applications and files.
    pub fn new(apps: Vec<AppEntry>, files: FileIndex) -> Self {
        Self { apps, files }
    }

    /// Returns the best matches, best first, at most `limit`.
    ///
    /// An application scores by its name, its id, its keywords (half weight)
    /// and its description (quarter weight). Files score by name at
    /// three-quarter weight so applications rank first on equal matches.
    /// Ties are broken by kind (applications first) and then by title.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let mut hits = Vec::new();

        for app in &self.apps {
            let keyword_scores = app
                .keywords
                .iter()
                .filter_map(|keyword| fuzzy_score(query, keyword))
                .map(|score| score / 2);
            let best = fuzzy_score(query, &app.name)
                .into_iter()
                .chain(fuzzy_score(query, &app.id).map(|score| score * 9 / 10))
                .chain(keyword_scores)
                .chain(fuzzy_score(query, &app.comment).map(|score| score / 4))
                .max();
            if let Some(score) = best {
                hits.push(SearchHit {
                    kind: HitKind::App,
                    title: app.name.clone(),
                    detail: app.comment.clone(),
                    score,
                    target: app.id.clone(),
                });
            }
        }

        for file in self.files.entries() {
            if let Some(score) = fuzzy_score(query, &file.name) {
                let parent = file
                    .path
                    .parent()
                    .map(|parent| parent.display().to_string())
                    .unwrap_or_default();
                hits.push(SearchHit {
                    kind: HitKind::File,
                    title: file.name.clone(),
                    detail: parent,
                    score: score * 3 / 4,
                    target: file.path.display().to_string(),
                });
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then(a.kind.cmp(&b.kind))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then_with(|| a.target.cmp(&b.target))
        });
        hits.truncate(limit);
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    #[test]
    fn scores_rank_match_quality() {
        let exact = fuzzy_score("files", "Files").expect("match");
        let prefix = fuzzy_score("fil", "Files").expect("match");
        let word = fuzzy_score("man", "File Manager").expect("match");
        let substring = fuzzy_score("ile", "Files").expect("match");
        let subsequence = fuzzy_score("fmr", "File Manager").expect("match");
        assert_eq!(exact, 1000);
        assert!(exact > prefix && prefix > word && word > substring && substring > subsequence);
        assert!(subsequence >= 50);
    }

    #[test]
    fn matching_is_case_insensitive_and_strict() {
        assert!(fuzzy_score("TERM", "terminal").is_some());
        assert!(
            fuzzy_score("terminal", "TERM").is_none(),
            "the query must not be longer than a match"
        );
        assert_eq!(fuzzy_score("", "anything"), None);
        assert_eq!(fuzzy_score("   ", "anything"), None);
        assert_eq!(fuzzy_score("zzz", "terminal"), None);
        assert!(fuzzy_score("tml", "terminal").is_some());
        assert!(
            fuzzy_score("lmt", "terminal").is_none(),
            "letters must appear in order"
        );
    }

    #[test]
    fn closer_matches_score_higher() {
        assert!(fuzzy_score("fi", "Files") > fuzzy_score("fi", "Files and Folders"));
        assert!(fuzzy_score("ma", "File Manager") > fuzzy_score("ma", "Photo Image Maker Pro"));
        assert!(fuzzy_score("ab", "a b") > fuzzy_score("ab", "a    b"));
    }

    fn app(id: &str, name: &str, comment: &str, keywords: &[&str]) -> AppEntry {
        AppEntry {
            id: id.to_string(),
            name: name.to_string(),
            comment: comment.to_string(),
            exec: vec![id.to_string()],
            icon: None,
            categories: Vec::new(),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            terminal: false,
        }
    }

    #[test]
    fn searches_apps_by_name_keyword_and_comment() {
        let index = SearchIndex::new(
            vec![
                app(
                    "terminal",
                    "Terminal",
                    "Run commands",
                    &["shell", "console"],
                ),
                app("files", "Files", "Browse folders", &[]),
                app(
                    "monitor",
                    "System Monitor",
                    "Watch processes",
                    &["task manager"],
                ),
            ],
            FileIndex::default(),
        );

        let hits = index.search("term", 10);
        assert_eq!(hits[0].title, "Terminal");
        assert_eq!(hits[0].kind, HitKind::App);
        assert_eq!(hits[0].target, "terminal");

        assert_eq!(
            index.search("shell", 10)[0].title,
            "Terminal",
            "keywords match"
        );
        assert_eq!(index.search("task", 10)[0].title, "System Monitor");
        assert_eq!(
            index.search("folders", 10)[0].title,
            "Files",
            "descriptions match"
        );
        assert!(index.search("zzzz", 10).is_empty());
        assert!(index.search("", 10).is_empty());
    }

    #[test]
    fn name_matches_beat_comment_matches() {
        let index = SearchIndex::new(
            vec![
                app("notes", "Notes", "Write things down", &[]),
                app("editor", "Editor", "Edit notes and code", &[]),
            ],
            FileIndex::default(),
        );
        let hits = index.search("notes", 10);
        assert_eq!(hits[0].title, "Notes");
        assert_eq!(hits[1].title, "Editor");
        assert!(hits[0].score > hits[1].score);
    }

    #[test]
    fn indexes_files_with_limits_and_exclusions() {
        let dir = TempDir::new("rustnt-files").expect("temp dir");
        dir.write("report.txt", "").expect("write");
        dir.write(".hidden/secret.txt", "").expect("write");
        dir.write("docs/deep/deeper/buried.txt", "").expect("write");
        dir.write("docs/readme.md", "").expect("write");

        let roots = [dir.path().to_path_buf()];
        let shallow = FileIndex::build(&roots, 2, 1000);
        let names: Vec<&str> = shallow.entries().iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"report.txt"));
        assert!(names.contains(&"readme.md"));
        assert!(names.contains(&"deep"));
        assert!(
            !names.contains(&"secret.txt"),
            "hidden directories are skipped"
        );
        assert!(!names.contains(&".hidden"));
        assert!(!names.contains(&"deeper"), "depth limit is respected");

        let deep = FileIndex::build(&roots, 10, 1000);
        assert!(deep.entries().iter().any(|e| e.name == "buried.txt"));

        let capped = FileIndex::build(&roots, 10, 2);
        assert_eq!(capped.len(), 2);
        assert!(FileIndex::build(&[PathBuf::from("/nonexistent/rustnt")], 3, 10).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let dir = TempDir::new("rustnt-links").expect("temp dir");
        dir.write("real/file.txt", "").expect("write");
        std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("link"))
            .expect("symlink");
        let index = FileIndex::build(&[dir.path().to_path_buf()], 5, 100);
        assert_eq!(
            index
                .entries()
                .iter()
                .filter(|e| e.name == "file.txt")
                .count(),
            1
        );
        assert!(!index.entries().iter().any(|e| e.name == "link"));
    }

    #[test]
    fn combined_search_ranks_apps_before_files() {
        let dir = TempDir::new("rustnt-search").expect("temp dir");
        dir.write("notes.txt", "").expect("write");
        dir.write("notes-archive/old.txt", "").expect("write");
        let files = FileIndex::build(&[dir.path().to_path_buf()], 3, 100);
        let index = SearchIndex::new(vec![app("notes", "Notes", "", &[])], files);

        let hits = index.search("notes", 10);
        assert_eq!(hits[0].kind, HitKind::App);
        assert!(hits
            .iter()
            .any(|hit| hit.kind == HitKind::File && hit.title == "notes.txt"));
        assert!(hits.iter().any(|hit| hit.title == "notes-archive"));
        assert_eq!(index.search("notes", 1).len(), 1, "the limit applies");
    }
}
