use herd_core::error::{HerdError, ProjectError};
use herd_core::model::git_root::{GitRoot, GitRootHealth};
use crate::project::Registry;

/// Strategy for selecting which git root to create a new worktree in.
pub trait GitRootSelector: Send + Sync {
    fn select<'a>(
        &self,
        project_name: &str,
        registry: &'a Registry,
    ) -> Result<&'a GitRoot, HerdError>;
}

pub struct DefaultGitRootSelector;

impl GitRootSelector for DefaultGitRootSelector {
    fn select<'a>(
        &self,
        project_name: &str,
        registry: &'a Registry,
    ) -> Result<&'a GitRoot, HerdError> {
        let candidates = registry.git_roots_for_project(project_name);

        if candidates.is_empty() {
            return Err(ProjectError::NoGitRoots {
                name: project_name.into(),
            }
            .into());
        }

        let eligible: Vec<(&GitRoot, usize)> = candidates
            .into_iter()
            .filter(|c| registry.git_root_health(c.id) == GitRootHealth::Healthy)
            .map(|c| {
                let active = registry.active_worktree_count(c.id);
                (c, active)
            })
            .filter(|(c, active)| {
                c.max_worktrees.map_or(true, |limit| *active < limit)
            })
            .collect();

        if eligible.is_empty() {
            return Err(ProjectError::NoGitRoots {
                name: project_name.into(),
            }
            .into());
        }

        if let Some((preferred, _)) = eligible.iter().find(|(c, _)| c.preferred) {
            return Ok(preferred);
        }

        let best = eligible
            .into_iter()
            .min_by(|(a, a_active), (b, b_active)| {
                a_active
                    .cmp(b_active)
                    .then_with(|| a.created_at.cmp(&b.created_at))
            })
            .map(|(c, _)| c)
            .expect("eligible is non-empty");

        Ok(best)
    }
}
