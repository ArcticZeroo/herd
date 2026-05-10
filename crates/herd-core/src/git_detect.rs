use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::GitError;

/// Run a git command in the given directory and return stdout as a trimmed string.
fn run_git(dir: &Path, args: &[&str]) -> Result<String, GitError> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| GitError::CommandFailed {
            command: format!("git {}", args.first().unwrap_or(&"")),
            stderr: e.to_string(),
        })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: format!("git {}", args.first().unwrap_or(&"")),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Check if a path is inside a git repository.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn is_git_repo(path: &Path) -> bool {
    run_git(path, &["rev-parse", "--is-inside-work-tree"]).is_ok()
}

/// Get the root of the git repository containing `path`.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn git_repo_root(path: &Path) -> Option<PathBuf> {
    let root = run_git(path, &["rev-parse", "--show-toplevel"]).ok()?;
    if root.is_empty() {
        return None;
    }
    Some(PathBuf::from(root))
}

/// Get the remote URL (origin) for a git repo at `path`.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn git_detect_remote(path: &Path) -> Option<String> {
    let url = run_git(path, &["remote", "get-url", "origin"]).ok()?;
    if url.is_empty() { None } else { Some(url) }
}

/// Detect the main/default branch name.
///
/// Checks symbolic-ref `refs/remotes/origin/HEAD` first, then falls back to
/// checking if `main`, `master`, or `develop` exist locally.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn git_detect_main_branch(path: &Path) -> Option<String> {
    // Try symbolic-ref for origin/HEAD
    if let Ok(full) = run_git(path, &["symbolic-ref", "refs/remotes/origin/HEAD"]) {
        if let Some(branch) = full.strip_prefix("refs/remotes/origin/") {
            if !branch.is_empty() {
                return Some(branch.to_string());
            }
        }
    }

    // Fallback: check local branches
    for candidate in &["main", "master", "develop"] {
        if run_git(path, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{candidate}")]).is_ok() {
            return Some((*candidate).to_string());
        }
    }

    None
}

/// Extract a repository name from a remote URL.
///
/// Handles:
/// - `git@github.com:user/repo.git` → `repo`
/// - `https://github.com/user/repo.git` → `repo`
/// - `https://github.com/user/repo` → `repo`
fn repo_name_from_url(url: &str) -> Option<String> {
    let url = url.trim();
    // Take the last path/colon-separated component
    let last = url.rsplit(|c| c == '/' || c == ':').next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    if name.is_empty() { None } else { Some(name.to_string()) }
}

/// Infer a project name from the repository.
///
/// Tries the repo name parsed from the remote URL first, then falls back to
/// the directory name of the repository root.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn git_detect_repo_name(path: &Path) -> Option<String> {
    if let Some(url) = git_detect_remote(path) {
        if let Some(name) = repo_name_from_url(&url) {
            return Some(name);
        }
    }
    // Fallback: directory name of repo root (or the path itself)
    let root = git_repo_root(path).unwrap_or_else(|| path.to_path_buf());
    root.file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct GitWorktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub is_bare: bool,
    pub is_detached: bool,
}

/// List all worktrees for the git repo at `path`.
/// Runs `git worktree list --porcelain` and parses the output.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn git_detect_worktrees(path: &Path) -> Vec<GitWorktree> {
    let stdout = match run_git(path, &["worktree", "list", "--porcelain"]) {
        Ok(s) => s,
        Err(_) => return vec![],
    };

    parse_worktree_porcelain(&stdout)
}

/// Parse the porcelain output of `git worktree list --porcelain`.
fn parse_worktree_porcelain(output: &str) -> Vec<GitWorktree> {
    let mut worktrees = Vec::new();
    let mut current_path: Option<PathBuf> = None;
    let mut branch: Option<String> = None;
    let mut is_bare = false;
    let mut is_detached = false;

    for line in output.lines() {
        if line.is_empty() {
            // End of a worktree block
            if let Some(path) = current_path.take() {
                worktrees.push(GitWorktree {
                    path,
                    branch: branch.take(),
                    is_bare,
                    is_detached,
                });
            }
            branch = None;
            is_bare = false;
            is_detached = false;
        } else if let Some(rest) = line.strip_prefix("worktree ") {
            current_path = Some(PathBuf::from(rest));
        } else if let Some(rest) = line.strip_prefix("branch ") {
            branch = Some(
                rest.strip_prefix("refs/heads/")
                    .unwrap_or(rest)
                    .to_string(),
            );
        } else if line == "bare" {
            is_bare = true;
        } else if line == "detached" {
            is_detached = true;
        }
    }

    // Handle last block if file doesn't end with blank line
    if let Some(path) = current_path.take() {
        worktrees.push(GitWorktree {
            path,
            branch: branch.take(),
            is_bare,
            is_detached,
        });
    }

    worktrees
}

/// Information about a git branch, enriched with worktree presence.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchInfo {
    /// Short branch name (e.g. "feature-x", not "refs/heads/feature-x").
    pub name: String,
    /// Whether this is a remote-tracking branch (e.g. origin/feature-x).
    pub is_remote: bool,
    /// If a worktree exists for this branch, its path.
    pub worktree_path: Option<PathBuf>,
}

/// List all branches (local + remote) for a git repo, annotated with worktree info.
///
/// Runs `git branch -a --no-color` and cross-references with `git worktree list`.
/// Remote branches that also exist locally are deduplicated (local wins).
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn git_list_branches(path: &Path) -> Vec<BranchInfo> {
    let stdout = match run_git(path, &["branch", "-a", "--no-color"]) {
        Ok(s) => s,
        Err(_) => return vec![],
    };

    // Build worktree lookup: branch_name → worktree_path
    let worktrees = git_detect_worktrees(path);
    let wt_map: HashMap<String, PathBuf> = worktrees
        .into_iter()
        .filter_map(|wt| wt.branch.map(|b| (b, wt.path)))
        .collect();

    let mut seen_local: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut branches = Vec::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Strip git's branch markers: `*` = current, `+` = checked out in another worktree
        let name_part = trimmed
            .strip_prefix("* ")
            .or_else(|| trimmed.strip_prefix("+ "))
            .unwrap_or(trimmed);
        if name_part.contains("HEAD") && name_part.contains("->") {
            continue;
        }

        let (short_name, is_remote) = if let Some(rest) = name_part.strip_prefix("remotes/") {
            if let Some((_remote, branch)) = rest.split_once('/') {
                (branch.to_string(), true)
            } else {
                continue;
            }
        } else {
            (name_part.to_string(), false)
        };

        if !is_remote {
            seen_local.insert(short_name.clone());
        }

        branches.push(BranchInfo {
            worktree_path: wt_map.get(&short_name).cloned(),
            name: short_name,
            is_remote,
        });
    }

    // Deduplicate: remove remote entries that have a local counterpart
    branches.retain(|b| !b.is_remote || !seen_local.contains(&b.name));

    // Sort: local first, then alphabetical
    branches.sort_by(|a, b| {
        a.is_remote
            .cmp(&b.is_remote)
            .then_with(|| a.name.cmp(&b.name))
    });

    branches
}

/// Detect worktrees grouped by project git roots.
/// Returns a map from project name to detected worktrees.
///
/// # Blocking
/// This function performs synchronous I/O. In an async context, call via
/// `tokio::task::spawn_blocking`.
pub fn detect_worktrees_for_roots(git_roots: &[PathBuf]) -> HashMap<String, Vec<GitWorktree>> {
    let mut map = HashMap::new();
    for root in git_roots {
        if let Some(name) = root.file_name().and_then(|n| n.to_str()) {
            let wts = git_detect_worktrees(root);
            if !wts.is_empty() {
                map.insert(name.to_string(), wts);
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use tempfile::tempdir;

    /// Helper: run git in a directory.
    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("failed to run git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn init_repo(dir: &Path) {
        git(dir, &["init"]);
        git(dir, &["-c", "user.name=test", "-c", "user.email=t@t", "commit", "--allow-empty", "-m", "init"]);
    }

    #[test]
    fn test_is_git_repo() {
        let tmp = tempdir().unwrap();
        // Not a git repo yet
        assert!(!is_git_repo(tmp.path()));
        // After init
        init_repo(tmp.path());
        assert!(is_git_repo(tmp.path()));
    }

    #[test]
    fn test_git_repo_root() {
        let tmp = tempdir().unwrap();
        init_repo(tmp.path());
        let sub = tmp.path().join("a").join("b");
        std::fs::create_dir_all(&sub).unwrap();

        let root = git_repo_root(&sub).expect("should find root");
        // Canonicalize both to compare reliably on Windows
        let expected = dunce::canonicalize(tmp.path()).unwrap();
        let actual = dunce::canonicalize(&root).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn test_detect_remote() {
        let tmp = tempdir().unwrap();
        init_repo(tmp.path());
        // No remote yet
        assert!(git_detect_remote(tmp.path()).is_none());
        // Add remote
        git(tmp.path(), &["remote", "add", "origin", "https://github.com/user/myrepo.git"]);
        let remote = git_detect_remote(tmp.path()).expect("should find remote");
        assert_eq!(remote, "https://github.com/user/myrepo.git");
    }

    #[test]
    fn test_detect_main_branch() {
        let tmp = tempdir().unwrap();
        git(tmp.path(), &["init", "-b", "main"]);
        git(tmp.path(), &["-c", "user.name=test", "-c", "user.email=t@t", "commit", "--allow-empty", "-m", "init"]);
        let branch = git_detect_main_branch(tmp.path()).expect("should detect main");
        assert_eq!(branch, "main");
    }

    #[test]
    fn test_detect_repo_name_from_url() {
        // SSH style
        assert_eq!(repo_name_from_url("git@github.com:user/repo.git"), Some("repo".into()));
        // HTTPS with .git
        assert_eq!(repo_name_from_url("https://github.com/user/repo.git"), Some("repo".into()));
        // HTTPS without .git
        assert_eq!(repo_name_from_url("https://github.com/user/repo"), Some("repo".into()));
    }

    #[test]
    fn test_detect_repo_name_fallback() {
        let tmp = tempdir().unwrap();
        init_repo(tmp.path());
        // No remote — should fall back to directory name
        let name = git_detect_repo_name(tmp.path()).expect("should get name");
        let dir_name = tmp.path().file_name().unwrap().to_str().unwrap();
        assert_eq!(name, dir_name);
    }

    #[test]
    fn test_repo_name_from_url_trailing_slash() {
        // Trailing slash results in empty last component, so None
        assert_eq!(repo_name_from_url("https://github.com/user/repo/"), None);
    }

    #[test]
    fn test_repo_name_from_url_empty() {
        assert_eq!(repo_name_from_url(""), None);
    }

    #[test]
    fn test_repo_name_from_url_ssh_colon_style() {
        assert_eq!(repo_name_from_url("git@github.com:user/repo.git"), Some("repo".into()));
    }

    #[test]
    fn test_non_git_dir_returns_none() {
        let tmp = tempdir().unwrap();
        assert!(!is_git_repo(tmp.path()));
        assert!(git_repo_root(tmp.path()).is_none());
        assert!(git_detect_remote(tmp.path()).is_none());
        assert!(git_detect_main_branch(tmp.path()).is_none());
    }

    #[test]
    fn test_detect_worktrees_single() {
        let tmp = tempdir().unwrap();
        init_repo(tmp.path());
        let wts = git_detect_worktrees(tmp.path());
        assert_eq!(wts.len(), 1);
        assert!(!wts[0].is_bare);
        assert!(!wts[0].is_detached);
    }

    #[test]
    fn test_detect_worktrees_multiple() {
        let tmp = tempdir().unwrap();
        init_repo(tmp.path());
        // Create a branch for the worktree
        git(tmp.path(), &["branch", "feature-x"]);
        let wt_path = tmp.path().join("wt-feature");
        git(
            tmp.path(),
            &[
                "worktree",
                "add",
                wt_path.to_str().unwrap(),
                "feature-x",
            ],
        );
        let wts = git_detect_worktrees(tmp.path());
        assert_eq!(wts.len(), 2);
        // One should be feature-x
        let feature_wt = wts.iter().find(|w| w.branch.as_deref() == Some("feature-x"));
        assert!(feature_wt.is_some(), "should find feature-x worktree");
    }

    #[test]
    fn test_detect_worktrees_non_git() {
        let tmp = tempdir().unwrap();
        let wts = git_detect_worktrees(tmp.path());
        assert!(wts.is_empty());
    }

    #[test]
    fn test_detect_worktrees_branch_parsing() {
        let input = "worktree /path/to/main\nHEAD abc123\nbranch refs/heads/main\n\nworktree /path/to/feature\nHEAD def456\nbranch refs/heads/feature-branch\n\nworktree /path/to/detached\nHEAD 789abc\ndetached\n\n";
        let wts = parse_worktree_porcelain(input);
        assert_eq!(wts.len(), 3);
        assert_eq!(wts[0].branch.as_deref(), Some("main"));
        assert_eq!(wts[1].branch.as_deref(), Some("feature-branch"));
        assert!(wts[2].branch.is_none());
        assert!(wts[2].is_detached);
        assert!(!wts[0].is_bare);
    }
}
