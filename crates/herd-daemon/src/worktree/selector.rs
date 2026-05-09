use herd_core::error::{HerdError, ProjectError};
use herd_core::model::checkout::{Checkout, CheckoutHealth};
use crate::project::Registry;

/// Strategy for selecting which checkout to create a new worktree in.
pub trait CheckoutSelector: Send + Sync {
    fn select<'a>(
        &self,
        project_name: &str,
        registry: &'a Registry,
    ) -> Result<&'a Checkout, HerdError>;
}

pub struct DefaultCheckoutSelector;

impl CheckoutSelector for DefaultCheckoutSelector {
    fn select<'a>(
        &self,
        project_name: &str,
        registry: &'a Registry,
    ) -> Result<&'a Checkout, HerdError> {
        let candidates = registry.checkouts_for_project(project_name);

        if candidates.is_empty() {
            return Err(ProjectError::NoCheckouts {
                name: project_name.into(),
            }
            .into());
        }

        let eligible: Vec<(&Checkout, usize)> = candidates
            .into_iter()
            .filter(|c| registry.checkout_health(c.id) == CheckoutHealth::Healthy)
            .map(|c| {
                let active = registry.active_worktree_count(c.id);
                (c, active)
            })
            .filter(|(c, active)| {
                c.max_worktrees.map_or(true, |limit| *active < limit)
            })
            .collect();

        if eligible.is_empty() {
            return Err(ProjectError::NoCheckouts {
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
