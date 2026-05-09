//! Raw PTY relay: connects to the daemon's AgentService.AttachToAgent
//! bidirectional stream, puts the local terminal in raw mode, and relays
//! stdin↔daemon↔PTY.

use anyhow::{Context, Result};
use crossterm::event::{Event, EventStream};
use crossterm::terminal;
use futures::StreamExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tonic::Request;

use herd_proto::agent_input::Payload as InputPayload;
use herd_proto::agent_output::Payload as OutputPayload;
use herd_proto::{AgentInput, AttachRequest, ResizeRequest};
use herd_proto::agent_service_client::AgentServiceClient;

/// Drop guard that restores terminal mode on exit (including panics).
struct RawModeGuard;

impl RawModeGuard {
    fn enable() -> Result<Self> {
        terminal::enable_raw_mode().context("failed to enable raw mode")?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

pub async fn run_attach(endpoint: &str, task_id: &str) -> Result<()> {
    let mut client = AgentServiceClient::connect(endpoint.to_string())
        .await
        .context("failed to connect to daemon")?;

    let (cols, rows) = terminal::size().context("failed to get terminal size")?;

    // Channel for sending AgentInput messages to the gRPC stream
    let (tx, rx) = tokio::sync::mpsc::channel::<AgentInput>(64);
    let rx_stream = tokio_stream::wrappers::ReceiverStream::new(rx);

    // Send initial attach request
    tx.send(AgentInput {
        payload: Some(InputPayload::Attach(AttachRequest {
            agent_id: task_id.to_string(),
            cols: cols as u32,
            rows: rows as u32,
        })),
    })
    .await?;

    // Open bidirectional stream
    let response = client
        .attach_to_agent(Request::new(rx_stream))
        .await
        .context("AttachToAgent RPC failed")?;

    let mut server_stream = response.into_inner();

    // Wait for initial AttachResponse with scrollback
    let first_msg = server_stream
        .message()
        .await
        .context("stream error")?
        .context("server closed stream before AttachResponse")?;

    let _guard = RawModeGuard::enable()?;

    let mut stdout = tokio::io::stdout();

    if let Some(OutputPayload::Attached(attach_resp)) = first_msg.payload {
        if !attach_resp.scrollback.is_empty() {
            stdout.write_all(&attach_resp.scrollback).await?;
            stdout.flush().await?;
        }
    }

    // Spawn tasks for the relay loop
    let tx_stdin = tx.clone();

    // Stdin reader task
    let stdin_handle = tokio::spawn(async move {
        let mut stdin = tokio::io::stdin();
        let mut buf = [0u8; 4096];
        loop {
            match stdin.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    let msg = AgentInput {
                        payload: Some(InputPayload::StdinData(buf[..n].to_vec())),
                    };
                    if tx_stdin.send(msg).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    // Resize event listener
    let tx_resize = tx.clone();
    let resize_handle = tokio::spawn(async move {
        let mut reader = EventStream::new();
        while let Some(Ok(event)) = reader.next().await {
            if let Event::Resize(cols, rows) = event {
                let msg = AgentInput {
                    payload: Some(InputPayload::Resize(ResizeRequest {
                        cols: cols as u32,
                        rows: rows as u32,
                    })),
                };
                if tx_resize.send(msg).await.is_err() {
                    break;
                }
            }
        }
    });

    // Read server output and write to stdout
    loop {
        match server_stream.message().await {
            Ok(Some(msg)) => match msg.payload {
                Some(OutputPayload::StdoutData(data)) => {
                    stdout.write_all(&data).await?;
                    stdout.flush().await?;
                }
                Some(OutputPayload::StatusChange(status)) => {
                    tracing::debug!(?status, "agent status changed");
                }
                Some(OutputPayload::Detached(notice)) => {
                    // Terminal will be restored by _guard drop
                    eprintln!("\r\n[detached: {}]", notice.reason);
                    break;
                }
                Some(OutputPayload::Attached(_)) => {
                    // Unexpected second attach response, ignore
                }
                None => {}
            },
            Ok(None) => {
                eprintln!("\r\n[connection closed]");
                break;
            }
            Err(e) => {
                eprintln!("\r\n[stream error: {}]", e);
                break;
            }
        }
    }

    stdin_handle.abort();
    resize_handle.abort();

    // _guard dropped here, restoring terminal
    Ok(())
}

#[cfg(test)]
mod tests {
    use crossterm::terminal;

    use super::RawModeGuard;

    #[test]
    fn test_attach_terminal_restore() {
        // Verify the drop guard restores terminal mode.
        // We can only test this in a real terminal, so we just verify
        // the guard can be constructed and dropped without panic when
        // raw mode is already disabled.
        let was_raw = terminal::is_raw_mode_enabled().unwrap_or(false);

        // If we're not in a real terminal, skip
        if terminal::enable_raw_mode().is_ok() {
            let guard = RawModeGuard;
            assert!(terminal::is_raw_mode_enabled().unwrap_or(false));
            drop(guard);
            assert!(!terminal::is_raw_mode_enabled().unwrap_or(true));
        }

        if was_raw {
            let _ = terminal::enable_raw_mode();
        }
    }
}
