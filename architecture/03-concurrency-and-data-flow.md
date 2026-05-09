# Concurrency Model & Data Flow

## Async Runtime: Tokio

All I/O-bound work runs on the tokio runtime. CPU-bound or blocking work
(SQLite queries, PTY reads) uses `spawn_blocking`.

```rust
#[tokio::main]
async fn main() -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    // ...
}
```

## Concurrency Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                        herd-daemon                              │
│                                                                 │
│  ┌─────────────┐    ┌──────────────────┐   ┌────────────────┐  │
│  │ gRPC Server  │    │ ProcessManager   │   │  PtyRegistry   │  │
│  │  (tonic)     │    │                  │   │                │  │
│  │              │    │ DashMap<AgentId,  │   │ DashMap<AgentId│  │
│  │  Handles     │───►│  ProcessHandle>  │◄──│  PtySession>   │  │
│  │  concurrent  │    │                  │   │                │  │
│  │  RPCs via    │    │  Arc + DashMap   │   │  broadcast::   │  │
│  │  tokio tasks │    │  = lock-free     │   │  Sender per    │  │
│  │              │    │  concurrent map  │   │  session       │  │
│  └──────┬───────┘    └────────┬─────────┘   └───────┬────────┘  │
│         │                     │                     │           │
│         │    ┌────────────────┴──────────────────────┘           │
│         │    │                                                   │
│         ▼    ▼                                                   │
│  ┌─────────────────┐                                            │
│  │    Database      │   ← spawn_blocking for rusqlite calls     │
│  │  (r2d2 pool)    │   ← WAL mode: concurrent reads ok         │
│  └─────────────────┘                                            │
└─────────────────────────────────────────────────────────────────┘
```

## Key Synchronization Primitives

| What                    | Primitive                          | Why                                          |
|-------------------------|------------------------------------|----------------------------------------------|
| Process registry        | `DashMap<AgentId, ProcessHandle>`   | Concurrent read-heavy map, rare writes       |
| PTY session registry    | `DashMap<AgentId, PtySession>`     | Same reasoning                               |
| Scrollback buffer       | `parking_lot::Mutex`               | Short critical sections, no async needed     |
| Process status notify   | `tokio::sync::watch`               | Single-producer, multi-consumer status       |
| PTY output fan-out      | `tokio::sync::broadcast`           | One writer (read loop), N readers (clients)  |
| Shutdown coordination   | `tokio_util::CancellationToken`    | Hierarchical cancellation                    |
| DB connection pool      | `r2d2::Pool`                       | Thread-safe connection checkout              |
| Attach exclusivity      | `DashMap<AgentId, ClientId>`       | Fast check-and-set for attach locking        |

## Data Flow: AttachToAgent (most complex path)

```
TUI Client                    gRPC Server                  PtyRegistry
    │                             │                             │
    │─── AgentInput::Attach ────►│                             │
    │                             │── attach(agent_id, ───────►│
    │                             │         client_id)          │
    │                             │                             │── check: already attached?
    │                             │                             │── get scrollback snapshot
    │                             │                             │── subscribe to broadcast
    │                             │◄── AttachHandle ────────────│
    │                             │                             │
    │◄── AgentOutput::Attached ──│  (scrollback data)          │
    │    (scrollback bytes)       │                             │
    │                             │                             │
    │                             │    ┌──── PTY read loop ─────│
    │                             │    │  (spawn_blocking)      │
    │                             │    ▼                        │
    │◄── AgentOutput::stdout ────│◄── broadcast::Receiver      │
    │◄── AgentOutput::stdout ────│                             │
    │                             │                             │
    │─── AgentInput::stdin ─────►│── write_input() ───────────►│── write to PTY master
    │                             │                             │
    │─── AgentInput::resize ────►│── resize() ────────────────►│── resize PTY
    │                             │                             │
    │    (client disconnects)     │                             │
    │─── stream closed ─────────►│── DetachGuard::drop() ─────►│── detach(agent_id)
```

## Data Flow: CreateTask + Start Agent

```
TUI Client                  TaskService              ProcessManager         PtyRegistry
    │                           │                         │                      │
    │── CreateTask ────────────►│                         │                      │
    │                           │── db.create_task() ────►│                      │
    │                           │── db.create_config() ──►│                      │
    │                           │                         │                      │
    │   (if auto_start=true)    │                         │                      │
    │                           │── spawn(config) ───────►│                      │
    │                           │                         │── create PTY ───────►│
    │                           │                         │◄── PtyChildPair ─────│
    │                           │                         │                      │
    │                           │                         │── spawn child process │
    │                           │                         │── tokio::spawn(      │
    │                           │                         │     monitor_task)    │
    │                           │                         │                      │
    │                           │                         │── db.create_session()│
    │                           │◄── Task (with agent) ──│                      │
    │◄── Task ─────────────────│                         │                      │
```

## Thread Usage

| Thread Pool       | Used For                                    |
|-------------------|---------------------------------------------|
| tokio worker      | gRPC handlers, stream processing, timers    |
| spawn_blocking    | SQLite queries, PTY read(), process wait()  |
| r2d2 pool (3-5)   | SQLite connections                          |

The daemon should use at most ~10 OS threads total under normal load. Each
agent process is a separate OS process (not a thread).

## Backpressure

- PTY `broadcast::Sender` has a bounded capacity (e.g., 256 messages).
  If a slow client can't keep up, `RecvError::Lagged` is returned.
  The gRPC handler catches this and sends a warning to the client, then
  re-syncs from the scrollback buffer.

- gRPC streaming uses tonic's built-in flow control (HTTP/2 window).

- SQLite writes are serialized by WAL mode. Under heavy concurrent task
  creation, the `busy_timeout` PRAGMA (5s) prevents immediate failures.
