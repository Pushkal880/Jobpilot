//! Chrome Native Messaging host binary.
//!
//! Chrome launches this process for each `chrome.runtime.connectNative("com.jobpilot.host")`
//! call. It reads 4-byte LE length-prefixed JSON from stdin, forwards it over a Windows
//! Named Pipe to the running Tauri `jobpilot.exe` process, reads responses from the pipe,
//! and writes them back to stdout in the same length-prefixed format.

use std::io::{self, Read, Write};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::ClientOptions;

const PIPE_NAME: &str = r"\\.\pipe\jobpilot";
const MAX_MESSAGE_SIZE: usize = 64 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(30);

fn log_line(msg: &str) {
    eprintln!("{msg}");
    if let Some(dir) = std::env::var_os("TEMP") {
        let path = std::path::Path::new(&dir).join("jobpilot_native_host.log");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "[{:?}] {msg}", std::time::SystemTime::now());
        }
    }
}

fn extract_message_kind(data: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(data)
        .ok()
        .and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(String::from))
        .unwrap_or_else(|| "unknown".to_string())
}

fn read_stdin_message() -> io::Result<Vec<u8>> {
    let mut header = [0u8; 4];
    io::stdin().read_exact(&mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "zero-length message",
        ));
    }
    if len > MAX_MESSAGE_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("message too large: {len}"),
        ));
    }
    let mut body = vec![0u8; len];
    io::stdin().read_exact(&mut body)?;
    Ok(body)
}

fn write_stdout_message(data: &[u8]) -> io::Result<()> {
    let len = data.len() as u32;
    io::stdout().write_all(&len.to_le_bytes())?;
    io::stdout().write_all(data)?;
    io::stdout().flush()?;
    Ok(())
}

async fn pipe_read_frame(
    pipe: &mut tokio::net::windows::named_pipe::NamedPipeClient,
) -> io::Result<Vec<u8>> {
    let mut header = [0u8; 4];
    pipe.read_exact(&mut header).await?;
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_MESSAGE_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("pipe message too large: {len}"),
        ));
    }
    let mut body = vec![0u8; len];
    pipe.read_exact(&mut body).await?;
    Ok(body)
}

async fn pipe_write_frame(
    pipe: &mut tokio::net::windows::named_pipe::NamedPipeClient,
    data: &[u8],
) -> io::Result<()> {
    let len = data.len() as u32;
    pipe.write_all(&len.to_le_bytes()).await?;
    pipe.write_all(data).await?;
    pipe.flush().await?;
    Ok(())
}

async fn run() -> io::Result<()> {
    // Phase 1: Read the handshake from Chrome's stdin FIRST (blocking, synchronous).
    // Chrome sends the handshake via port.postMessage() immediately after connectNative().
    log_line("[native_host] waiting for handshake on stdin");
    let handshake_msg = match read_stdin_message() {
        Ok(msg) => {
            log_line(&format!(
                "[native_host] received handshake from Chrome ({} bytes, kind={})",
                msg.len(),
                extract_message_kind(&msg)
            ));
            msg
        }
        Err(e) => {
            log_line(&format!(
                "[native_host] failed to read handshake from stdin: {e}"
            ));
            return Err(e);
        }
    };

    // Phase 2: Connect to the Tauri pipe
    log_line("[native_host] connecting to Tauri pipe");
    let deadline = tokio::time::Instant::now() + CONNECT_TIMEOUT;
    let mut pipe = loop {
        match ClientOptions::new().open(PIPE_NAME) {
            Ok(client) => break client,
            Err(e) if tokio::time::Instant::now() < deadline => {
                log_line(&format!("[native_host] pipe not ready, retrying: {e}"));
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            Err(e) => {
                log_line(&format!("[native_host] giving up connecting to pipe: {e}"));
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    format!("failed to connect to Tauri pipe: {e}"),
                ));
            }
        }
    };
    log_line("[native_host] connected to Tauri pipe");

    // Phase 3: Forward the handshake to the pipe and wait for the response
    log_line("[native_host] writing handshake to pipe");
    pipe_write_frame(&mut pipe, &handshake_msg).await?;
    log_line("[native_host] handshake written, waiting for response from pipe");

    let response = match tokio::time::timeout(READ_TIMEOUT, pipe_read_frame(&mut pipe)).await {
        Ok(Ok(data)) => {
            log_line(&format!(
                "[native_host] got handshake response ({} bytes, kind={})",
                data.len(),
                extract_message_kind(&data)
            ));
            data
        }
        Ok(Err(e)) => {
            log_line(&format!(
                "[native_host] pipe read error during handshake: {e}"
            ));
            return Err(e);
        }
        Err(_) => {
            log_line("[native_host] timeout waiting for handshake response");
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "handshake response timeout",
            ));
        }
    };

    // Write handshake response back to Chrome
    write_stdout_message(&response)?;
    log_line("[native_host] handshake response forwarded to Chrome");

    // Phase 4: Enter the relay loop
    let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(16);

    std::thread::spawn(move || {
        loop {
            match read_stdin_message() {
                Ok(msg) => {
                    if stdin_tx.blocking_send(msg).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    log_line(&format!(
                        "[native_host] stdin read error (Chrome disconnected?): {e}"
                    ));
                    break;
                }
            }
        }
    });

    log_line("[native_host] entering relay loop");
    loop {
        tokio::select! {
            msg = stdin_rx.recv() => {
                match msg {
                    Some(data) => {
                        pipe_write_frame(&mut pipe, &data).await?;
                    }
                    None => {
                        log_line("[native_host] stdin channel closed, exiting");
                        break;
                    }
                }
            }
            frame = tokio::time::timeout(READ_TIMEOUT, pipe_read_frame(&mut pipe)) => {
                match frame {
                    Ok(Ok(data)) => {
                        write_stdout_message(&data)?;
                    }
                    Ok(Err(e)) => {
                        log_line(&format!("[native_host] pipe read error: {e}"));
                        break;
                    }
                    Err(_) => {
                        continue;
                    }
                }
            }
        }
    }

    Ok(())
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        log_line(&format!("[native_host] PANIC: {info}"));
    }));

    let args: Vec<String> = std::env::args().collect();
    log_line(&format!(
        "[native_host] starting, pid={}, args={:?}, cwd={:?}",
        std::process::id(),
        args,
        std::env::current_dir()
    ));

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            log_line(&format!("[native_host] failed to build tokio runtime: {e}"));
            std::process::exit(1);
        }
    };

    if let Err(e) = rt.block_on(run()) {
        log_line(&format!("[native_host] fatal: {e}"));
        std::process::exit(1);
    }

    log_line("[native_host] exiting normally");
}
