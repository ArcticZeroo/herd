//! Raw PTY relay: connects to the daemon's AgentService.AttachToAgent
//! bidirectional stream, puts the local terminal in raw mode, and relays
//! stdin↔daemon↔PTY.

use anyhow::{Context, Result};
use crossterm::event::EventStream;
use crossterm::terminal;
use futures::StreamExt;
use tokio::io::AsyncWriteExt;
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
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::DisableMouseCapture
        );
        let _ = terminal::disable_raw_mode();
    }
}

/// Compute the xterm modifier parameter: 1 + (shift?1:0) + (alt?2:0) + (ctrl?4:0).
/// Returns 0 if no modifiers, meaning "use the plain sequence".
fn modifier_param(mods: &crossterm::event::KeyModifiers) -> u8 {
    use crossterm::event::KeyModifiers;
    let mut p: u8 = 0;
    if mods.contains(KeyModifiers::SHIFT) { p += 1; }
    if mods.contains(KeyModifiers::ALT) { p += 2; }
    if mods.contains(KeyModifiers::CONTROL) { p += 4; }
    p
}

/// Build CSI sequence with optional modifier: \x1b[1;{mod}{letter} or \x1b[{letter}
fn modified_csi(letter: u8, mods: &crossterm::event::KeyModifiers) -> Vec<u8> {
    let p = modifier_param(mods);
    if p == 0 {
        vec![0x1b, b'[', letter]
    } else {
        format!("\x1b[1;{}{}", p + 1, letter as char).into_bytes()
    }
}

/// Build tilde sequence with optional modifier: \x1b[{n};{mod}~ or \x1b[{n}~
fn modified_tilde(n: u8, mods: &crossterm::event::KeyModifiers) -> Vec<u8> {
    let p = modifier_param(mods);
    if p == 0 {
        format!("\x1b[{n}~").into_bytes()
    } else {
        format!("\x1b[{n};{}~", p + 1).into_bytes()
    }
}

/// Convert a crossterm KeyEvent into raw bytes suitable for a PTY.
fn key_event_to_bytes(event: &crossterm::event::KeyEvent) -> Option<Vec<u8>> {
    use crossterm::event::{KeyCode, KeyModifiers};

    let mods = event.modifiers;
    match event.code {
        KeyCode::Char(c) => {
            if mods.contains(KeyModifiers::CONTROL) {
                // Ctrl+letter → ASCII control code (1-26)
                let ctrl = (c.to_ascii_lowercase() as u8).wrapping_sub(b'a').wrapping_add(1);
                Some(vec![ctrl])
            } else if mods.contains(KeyModifiers::ALT) {
                // Alt+char → ESC followed by char
                let mut bytes = vec![0x1b];
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                Some(bytes)
            } else {
                let mut buf = [0u8; 4];
                Some(c.encode_utf8(&mut buf).as_bytes().to_vec())
            }
        }
        KeyCode::Enter => Some(vec![b'\r']),
        KeyCode::Backspace => Some(vec![0x7f]),
        KeyCode::Tab => {
            if mods.contains(KeyModifiers::SHIFT) {
                Some(b"\x1b[Z".to_vec())
            } else {
                Some(vec![b'\t'])
            }
        }
        KeyCode::BackTab => Some(b"\x1b[Z".to_vec()),
        KeyCode::Esc => Some(vec![0x1b]),
        KeyCode::Up => Some(modified_csi(b'A', &mods)),
        KeyCode::Down => Some(modified_csi(b'B', &mods)),
        KeyCode::Right => Some(modified_csi(b'C', &mods)),
        KeyCode::Left => Some(modified_csi(b'D', &mods)),
        KeyCode::Home => Some(modified_csi(b'H', &mods)),
        KeyCode::End => Some(modified_csi(b'F', &mods)),
        KeyCode::PageUp => Some(modified_tilde(5, &mods)),
        KeyCode::PageDown => Some(modified_tilde(6, &mods)),
        KeyCode::Insert => Some(modified_tilde(2, &mods)),
        KeyCode::Delete => Some(modified_tilde(3, &mods)),
        KeyCode::F(n) => {
            let seq = match n {
                1 => "\x1bOP",
                2 => "\x1bOQ",
                3 => "\x1bOR",
                4 => "\x1bOS",
                5 => "\x1b[15~",
                6 => "\x1b[17~",
                7 => "\x1b[18~",
                8 => "\x1b[19~",
                9 => "\x1b[20~",
                10 => "\x1b[21~",
                11 => "\x1b[23~",
                12 => "\x1b[24~",
                _ => return None,
            };
            Some(seq.as_bytes().to_vec())
        }
        _ => None,
    }
}

/// Convert a crossterm MouseEvent into SGR mouse protocol bytes for the PTY.
fn mouse_event_to_bytes(event: &crossterm::event::MouseEvent) -> Option<Vec<u8>> {
    use crossterm::event::MouseEventKind;

    // SGR mouse protocol: \x1b[<button;col;row M/m
    let (button, suffix) = match event.kind {
        MouseEventKind::ScrollUp => (64, 'M'),
        MouseEventKind::ScrollDown => (65, 'M'),
        MouseEventKind::ScrollLeft => (66, 'M'),
        MouseEventKind::ScrollRight => (67, 'M'),
        MouseEventKind::Down(btn) => {
            let b = match btn {
                crossterm::event::MouseButton::Left => 0,
                crossterm::event::MouseButton::Middle => 1,
                crossterm::event::MouseButton::Right => 2,
            };
            (b, 'M')
        }
        MouseEventKind::Up(btn) => {
            let b = match btn {
                crossterm::event::MouseButton::Left => 0,
                crossterm::event::MouseButton::Middle => 1,
                crossterm::event::MouseButton::Right => 2,
            };
            (b, 'm')
        }
        MouseEventKind::Drag(btn) => {
            let b = match btn {
                crossterm::event::MouseButton::Left => 32,
                crossterm::event::MouseButton::Middle => 33,
                crossterm::event::MouseButton::Right => 34,
            };
            (b, 'M')
        }
        MouseEventKind::Moved => return None,
    };

    // SGR format: \x1b[<Btn;Col;Row M/m  (1-based col/row)
    let col = event.column + 1;
    let row = event.row + 1;
    Some(format!("\x1b[<{button};{col};{row}{suffix}").into_bytes())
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

    // Combined stdin + resize reader using crossterm events.
    // crossterm in raw mode captures ALL input including arrow keys,
    // so we must use it as the sole input source (not tokio::io::stdin).
    // Enable mouse capture so scroll events reach the PTY.
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);

    let stdin_handle = tokio::spawn(async move {
        use crossterm::event::{Event as CEvent, KeyEventKind, MouseEventKind};

        let mut reader = EventStream::new();
        while let Some(event_result) = reader.next().await {
            match event_result {
                Ok(CEvent::Key(key_event)) => {
                    // Only handle Press events — ignore Release/Repeat to avoid double-firing
                    if key_event.kind != KeyEventKind::Press {
                        continue;
                    }
                    // Convert key event to raw bytes for the PTY
                    if let Some(bytes) = key_event_to_bytes(&key_event) {
                        let msg = AgentInput {
                            payload: Some(InputPayload::StdinData(bytes)),
                        };
                        if tx_stdin.send(msg).await.is_err() {
                            break;
                        }
                    }
                }
                Ok(CEvent::Mouse(mouse_event)) => {
                    // Forward scroll events as ANSI mouse sequences
                    if let Some(bytes) = mouse_event_to_bytes(&mouse_event) {
                        let msg = AgentInput {
                            payload: Some(InputPayload::StdinData(bytes)),
                        };
                        if tx_stdin.send(msg).await.is_err() {
                            break;
                        }
                    }
                }
                Ok(CEvent::Paste(text)) => {
                    let msg = AgentInput {
                        payload: Some(InputPayload::StdinData(text.into_bytes())),
                    };
                    if tx_stdin.send(msg).await.is_err() {
                        break;
                    }
                }
                Ok(CEvent::Resize(cols, rows)) => {
                    let msg = AgentInput {
                        payload: Some(InputPayload::Resize(ResizeRequest {
                            cols: cols as u32,
                            rows: rows as u32,
                        })),
                    };
                    if tx_stdin.send(msg).await.is_err() {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => break,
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
                Some(OutputPayload::Detached(notice)) => {
                    // Restore terminal before printing
                    drop(_guard);
                    eprintln!("\r\n[detached: {}]", notice.reason);
                    stdin_handle.abort();
                    return Ok(());
                }
                _ => {}
            },
            Ok(None) => {
                break;
            }
            Err(e) => {
                drop(_guard);
                eprintln!("\r\n[herd attach] stream error: {e}");
                break;
            }
        }
    }

    stdin_handle.abort();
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
