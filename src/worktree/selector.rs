use crate::error::{HerdError, ProjectError};
use crate::model::checkout::{Checkout, CheckoutHealth};
use crate::project::Registry;

/// Strategy for selecting which checkout to create a new worktree in.
///
/// # Algorithm
///
/// 1. **Filter** — discard checkouts that are unhealthy (missing on
///    disk, corrupt `.git`) or at their worktree capacity.
///
/// 2. **Prefer** — if exactly one checkout is marked `preferred`,
///    return it (provided it passes the filter).
///
/// 3. **Score** — rank remaining candidates by a simple heuristic:
///      • Fewer active worktrees = higher score (spread load)
///      • Higher per-checkout limit = higher score (more headroom)
///
/// 4. **Tie-break** — if scores are equal, pick the checkout that was
///    registered first (`created_at`).
///
/// This is deliberately simple.  The `CheckoutSelector` trait (below)
/// lets callers plug in a custom strategy if needed (e.g. prefer SSD
/// over HDD, prefer local over network, etc.).

// ─── Trait ──────────────────────────────────────────────────────────

/// Extension point for custom checkout selection logic.
pub trait CheckoutSelector: Send + Sync {
    /// Pick the best checkout from the registry for a new worktree.
    /// Returns `None` if no suitable checkout exists.
    fn select<'a>(
        &self,
        project_name: &str,
        registry: &'a Registry,
    ) -> Result<&'a Checkout, HerdError>;
}

// ─── Default implementation ─────────────────────────────────────────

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

        // 1. Filter to healthy checkouts with capacity.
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

        // 2. If there's a preferred checkout, use it.
        if let Some((preferred, _)) = eligible.iter().find(|(c, _)| c.preferred) {
            return Ok(preferred);
        }

        // 3. Score: fewest active worktrees wins; tie-break by earliest created_at.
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
