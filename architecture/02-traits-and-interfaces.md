# Key Traits and Interfaces

## 1. Process Management

```rust
/// Unique handle to a spawned agent process.
/// Wraps platform-specific PID + PTY master handle.
pub struct ProcessHandle {
    pub id: AgentId,
    pub task_id: TaskId,
    pub pid: u32,
    pub status: watch::Sender<ProcessStatus>,
    kill_tx: oneshot::Sender<()>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessStatus {
    Starting,
    Running,
    Exited { code: i32 },
    Crashed { signal: Option<i32> },
    Stopped,  // intentionally killed
}

/// Configures how a process should be spawned.
pub struct SpawnConfig {
    pub command: String,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub env: HashMap<String, String>,
    pub restart_policy: RestartPolicy,
    pub elevated: bool,  // run as Administrator on Windows
}

#[derive(Debug, Clone)]
pub enum RestartPolicy {
    Never,
    OnCrash { max_retries: u32, backoff: Duration },
    Always { backoff: Duration },
}

/// Central coordinator for all agent processes.
/// Thread-safe, shared via Arc.
pub struct ProcessManager {
    processes: DashMap<AgentId, ProcessHandle>,
    pty_registry: Arc<PtyRegistry>,
    db: Arc<Database>,
    config: Arc<Config>,
}

impl ProcessManager {
    pub async fn spawn(&self, config: SpawnConfig) -> Result<AgentId>;
    pub async fn kill(&self, id: &AgentId) -> Result<()>;
    pub async fn restart(&self, id: &AgentId) -> Result<()>;
    pub fn status(&self, id: &AgentId) -> Option<ProcessStatus>;
    pub fn subscribe_status(&self, id: &AgentId) -> Option<watch::Receiver<ProcessStatus>>;
}
```

## 2. PTY Management

```rust
/// A single PTY session owned by the daemon.
pub struct PtySession {
    master: PtyMaster,           // platform-specific PTY master fd/handle
    scrollback: ScrollbackBuffer,
    reader_task: JoinHandle<()>, // background task reading from PTY master
    output_tx: broadcast::Sender<Bytes>,  // fan-out to attached clients
}

/// Ring buffer of recent PTY output for "instant replay" on attach.
pub struct ScrollbackBuffer {
    buf: VecDeque<Bytes>,
    max_bytes: usize,
    current_bytes: usize,
}

impl ScrollbackBuffer {
    pub fn push(&mut self, data: Bytes);
    pub fn snapshot(&self) -> Vec<Bytes>;  // returns all buffered data
    pub fn clear(&mut self);
}

/// Manages attach/detach semantics for PTY sessions.
pub struct PtyRegistry {
    sessions: DashMap<AgentId, Arc<Mutex<PtySession>>>,
    attached: DashMap<AgentId, ClientId>,  // tracks who is attached
}

impl PtyRegistry {
    /// Create a new PTY and return the child's stdin/stdout for the process.
    pub fn create(&self, id: AgentId, scrollback_size: usize) -> Result<PtyChildPair>;

    /// Attach a client to a PTY. Returns scrollback + live stream.
    /// Fails if another client is already attached (or detaches them, policy-dependent).
    pub async fn attach(
        &self,
        agent_id: &AgentId,
        client_id: ClientId,
    ) -> Result<AttachHandle>;

    /// Detach a client from a PTY.
    pub fn detach(&self, agent_id: &AgentId, client_id: &ClientId);

    /// Write input to the PTY (from attached client).
    pub async fn write_input(&self, agent_id: &AgentId, data: Bytes) -> Result<()>;

    /// Destroy a PTY session (on process exit).
    pub fn destroy(&self, agent_id: &AgentId);
}

/// Returned from attach() — gives the client everything it needs.
pub struct AttachHandle {
    pub scrollback: Vec<Bytes>,
    pub live_stream: broadcast::Receiver<Bytes>,
    pub _detach_guard: DetachGuard, // auto-detaches on drop
}
```

## 3. Git Worktree Management

```rust
pub struct WorktreeManager {
    base_repo: PathBuf,
}

impl WorktreeManager {
    pub fn create(&self, branch: &str, path: &Path) -> Result<WorktreeInfo>;
    pub fn list(&self) -> Result<Vec<WorktreeInfo>>;
    pub fn remove(&self, path: &Path) -> Result<()>;
    pub fn status(&self, path: &Path) -> Result<WorktreeStatus>;
}

pub struct WorktreeInfo {
    pub path: PathBuf,
    pub branch: String,
    pub head_commit: String,
    pub is_dirty: bool,
}
```

## 4. Database Layer

```rust
/// All database operations go through this. Wraps a connection pool.
/// Each domain has its own repository struct for separation.
pub struct Database {
    pool: Pool<SqliteConnectionManager>,
}

#[async_trait]
pub trait ProjectRepo {
    async fn create(&self, project: &NewProject) -> Result<Project>;
    async fn get(&self, id: &ProjectId) -> Result<Option<Project>>;
    async fn list(&self) -> Result<Vec<Project>>;
    async fn update(&self, project: &Project) -> Result<()>;
    async fn delete(&self, id: &ProjectId) -> Result<()>;
}

#[async_trait]
pub trait TaskRepo {
    async fn create(&self, task: &NewTask) -> Result<Task>;
    async fn get(&self, id: &TaskId) -> Result<Option<Task>>;
    async fn list_by_project(&self, project_id: &ProjectId) -> Result<Vec<Task>>;
    async fn update_status(&self, id: &TaskId, status: TaskStatus) -> Result<()>;
    async fn search(&self, query: &str) -> Result<Vec<Task>>;
    async fn delete(&self, id: &TaskId) -> Result<()>;
}

#[async_trait]
pub trait AgentSessionRepo {
    async fn create(&self, session: &NewAgentSession) -> Result<AgentSession>;
    async fn get_by_task(&self, task_id: &TaskId) -> Result<Option<AgentSession>>;
    async fn update_status(&self, id: &AgentSessionId, status: ProcessStatus) -> Result<()>;
    async fn record_exit(&self, id: &AgentSessionId, code: i32) -> Result<()>;
}
```

## 5. Daemon Lifecycle

```rust
/// Top-level daemon struct. Owns all subsystems.
pub struct Daemon {
    config: Arc<Config>,
    db: Arc<Database>,
    process_manager: Arc<ProcessManager>,
    pty_registry: Arc<PtyRegistry>,
    worktree_manager: Arc<WorktreeManager>,
    grpc_server: GrpcServer,
    shutdown: CancellationToken,
    idle_tracker: IdleTracker,
}

impl Daemon {
    pub async fn start(config: Config) -> Result<Self>;
    pub async fn run(&self) -> Result<()>;          // blocks until shutdown
    pub async fn shutdown(&self) -> Result<()>;     // graceful shutdown

    /// Called by idle tracker when no clients connected for `idle_timeout`.
    async fn on_idle_timeout(&self);
}

/// Tracks client connections and triggers shutdown after idle period.
pub struct IdleTracker {
    active_clients: AtomicU32,
    idle_timeout: Duration,
    shutdown: CancellationToken,
}

impl IdleTracker {
    pub fn client_connected(&self);
    pub fn client_disconnected(&self);
}
```

## 6. gRPC Service Implementation Structs

```rust
// These are auto-generated by tonic from the proto file,
// but the implementation structs look like:

pub struct ProjectServiceImpl {
    db: Arc<Database>,
    worktree_manager: Arc<WorktreeManager>,
}

pub struct TaskServiceImpl {
    db: Arc<Database>,
    process_manager: Arc<ProcessManager>,
}

pub struct AgentServiceImpl {
    process_manager: Arc<ProcessManager>,
    pty_registry: Arc<PtyRegistry>,
    idle_tracker: Arc<IdleTracker>,
}
```
