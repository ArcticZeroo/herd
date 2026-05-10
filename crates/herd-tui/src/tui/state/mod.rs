pub mod app_state;

pub use app_state::*;

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use tokio::sync::mpsc;
    use uuid::Uuid;

    use herd_core::model::{AgentStatus, Project, Task, TaskStatus};

    use super::*;
    use crate::client::{DaemonClient, DaemonConfig};
    use crate::tui::actions::Action;

    fn make_client_and_tx() -> (DaemonClient, mpsc::UnboundedSender<Action>) {
        let (tx, _rx) = mpsc::unbounded_channel();
        let config = DaemonConfig::default();
        // We can't do async connect in a sync test, build manually
        let client = DaemonClient::stub(config);
        (client, tx)
    }

    fn make_project(name: &str) -> Project {
        let now = Utc::now();
        Project {
            id: Uuid::new_v4(),
            name: name.to_string(),
            remote_url: None,
            main_branch: "main".to_string(),
            setup_commands: vec![],
            agent_command: vec!["copilot".to_string()],
            working_dir: None,
            admin_required: false,
            max_worktrees: None,
            git_root_ids: vec![],
            created_at: now,
            updated_at: now,
        }
    }

    fn make_task(name: &str, project_id: Uuid, status: TaskStatus) -> Task {
        let now = Utc::now();
        Task {
            id: Uuid::new_v4(),
            project_id,
            name: name.to_string(),
            description: None,
            branch: format!("feature/{name}"),
            source_branch: None,
            worktree_id: None,
            agent_pid: None,
            status,
            agent_status: AgentStatus::NotStarted,
            initial_prompt: None,
            agent_session_id: None,
            agent_type: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn test_wizard_step_navigation() {
        assert_eq!(WizardStep::SelectProject.next(), Some(WizardStep::SelectWorktree));
        assert_eq!(WizardStep::SelectWorktree.next(), Some(WizardStep::BranchName));
        assert_eq!(WizardStep::BranchName.next(), Some(WizardStep::InitialPrompt));
        assert_eq!(WizardStep::InitialPrompt.next(), None);

        assert_eq!(WizardStep::InitialPrompt.prev(), Some(WizardStep::SelectWorktree));
        assert_eq!(WizardStep::BranchName.prev(), Some(WizardStep::SelectWorktree));
        assert_eq!(WizardStep::SelectWorktree.prev(), Some(WizardStep::SelectProject));
        assert_eq!(WizardStep::SelectProject.prev(), None);
    }

    #[test]
    fn test_app_state_tasks_by_project() {
        let (client, tx) = make_client_and_tx();
        let mut state = AppState::new(client, tx);

        let p1 = make_project("alpha");
        let p2 = make_project("beta");
        let p3 = make_project("empty");

        let t1 = make_task("t1", p1.id, TaskStatus::Active);
        let t2 = make_task("t2", p1.id, TaskStatus::Paused);
        let t3 = make_task("t3", p2.id, TaskStatus::Done);

        state.projects = vec![p1.clone(), p2.clone(), p3.clone()];
        state.tasks = vec![t1, t2, t3];

        let grouped = state.tasks_by_project();
        // Only projects with tasks
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].0.name, "alpha");
        assert_eq!(grouped[0].1.len(), 2);
        assert_eq!(grouped[1].0.name, "beta");
        assert_eq!(grouped[1].1.len(), 1);
    }

    #[test]
    fn test_app_state_active_count() {
        let (client, tx) = make_client_and_tx();
        let mut state = AppState::new(client, tx);

        let pid = Uuid::new_v4();
        state.tasks = vec![
            make_task("a", pid, TaskStatus::Active),
            make_task("b", pid, TaskStatus::Active),
            make_task("c", pid, TaskStatus::Done),
            make_task("d", pid, TaskStatus::Failed),
            make_task("e", pid, TaskStatus::Cancelled),
            make_task("f", pid, TaskStatus::Pending),
            make_task("g", pid, TaskStatus::Paused),
            make_task("h", pid, TaskStatus::Provisioning),
        ];

        // Active, Active, Pending, Paused, Provisioning = 5
        assert_eq!(state.active_task_count(), 5);
    }

    #[test]
    fn test_notification_expiry() {
        let fresh = Notification::info("hello");
        assert!(!fresh.is_expired());

        let old = Notification {
            message: "old".to_string(),
            level: NotificationLevel::Error,
            created_at: Utc::now() - chrono::Duration::seconds(10),
        };
        assert!(old.is_expired());
    }

    #[test]
    fn test_search_state_updates() {
        let mut search = TaskSearchState::default();
        assert_eq!(search.query, "");
        assert_eq!(search.cursor_pos, 0);
        assert_eq!(search.selected_index, 0);

        search.query.push_str("hello");
        search.cursor_pos = 5;
        search.selected_index = 2;

        assert_eq!(search.query, "hello");
        assert_eq!(search.cursor_pos, 5);
        assert_eq!(search.selected_index, 2);

        // Simulate clear on re-open
        search.query.clear();
        search.selected_index = 0;
        search.cursor_pos = 0;

        assert_eq!(search.query, "");
        assert_eq!(search.selected_index, 0);
    }
}
