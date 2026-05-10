use std::path::{Path, PathBuf};
use std::process::Command;

/// Check if a path is inside a git repository.
pub fn is_git_repo(path: &Path) -> bool {
    Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(path)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Get the root of the git repository containing `path`.
pub fn git_repo_root(path: &Path) -> Option<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let root = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if root.is_empty() {
        return None;
    }
    Some(PathBuf::from(root))
}

/// Get the remote URL (origin) for a git repo at `path`.
pub fn git_detect_remote(path: &Path) -> Option<String> {
    let output = Command::new("git")
        .args(["remote", "get-url", "origin"])
        .current_dir(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let url = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if url.is_empty() { None } else { Some(url) }
}

/// Detect the main/default branch name.
///
/// Checks symbolic-ref `refs/remotes/origin/HEAD` first, then falls back to
/// checking if `main`, `master`, or `develop` exist locally.
pub fn git_detect_main_branch(path: &Path) -> Option<String> {
    // Try symbolic-ref for origin/HEAD
    let output = Command::new("git")
        .args(["symbolic-ref", "refs/remotes/origin/HEAD"])
        .current_dir(path)
        .output()
        .ok();
    if let Some(ref o) = output {
        if o.status.success() {
            let full = String::from_utf8_lossy(&o.stdout).trim().to_string();
            // e.g. "refs/remotes/origin/main" -> "main"
            if let Some(branch) = full.strip_prefix("refs/remotes/origin/") {
                if !branch.is_empty() {
                    return Some(branch.to_string());
                }
            }
        }
    }

    // Fallback: check local branches
    for candidate in &["main", "master", "develop"] {
        let ok = Command::new("git")
            .args(["show-ref", "--verify", "--quiet", &format!("refs/heads/{candidate}")])
            .current_dir(path)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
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
    fn test_non_git_dir_returns_none() {
        let tmp = tempdir().unwrap();
        assert!(!is_git_repo(tmp.path()));
        assert!(git_repo_root(tmp.path()).is_none());
        assert!(git_detect_remote(tmp.path()).is_none());
        assert!(git_detect_main_branch(tmp.path()).is_none());
    }
}
