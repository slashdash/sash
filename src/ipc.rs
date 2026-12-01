// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

//! External control: `sash open`, `sash run`, `sash toggle` and friends.
//!
//! The app listens on a Unix socket in the config directory. The socket is
//! 0600 and the directory holding it is 0700, so only the user who owns the
//! session can connect; the request also carries the token from the 0600
//! `ipc-token` file as a second check. Nothing is broadcast: an earlier
//! design posted the token in a distributed notification, which any local
//! observer could read and replay.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Config;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ExternalCommand {
    Toggle,
    NewTab {
        dir: Option<PathBuf>,
    },
    Open {
        path: PathBuf,
    },
    Run {
        command: String,
        dir: Option<PathBuf>,
    },
    Settings,
}

#[cfg(unix)]
#[derive(Serialize)]
struct Outgoing<'a> {
    token: &'a str,
    command: &'a ExternalCommand,
}

#[cfg(unix)]
#[derive(Deserialize)]
struct Incoming {
    token: String,
    command: ExternalCommand,
}

/// Whether these arguments are for the client rather than the app or Rune's
/// headless snapshot tooling. Anything that starts with a dash (other than
/// help) belongs to the app, so `--snap`, `--script` and `--tree` still work.
pub fn wants_cli(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        None => false,
        Some("-h" | "--help" | "help") => true,
        Some(arg) => !arg.starts_with('-') && !arg.starts_with("-psn_"),
    }
}

/// Whether these arguments mean "open the app", including Finder's legacy
/// `-psn_` marker and Rune's tooling flags, which must never be forwarded.
pub fn is_second_launch(args: &[String]) -> bool {
    args.is_empty() || args.iter().all(|arg| arg.starts_with("-psn_"))
}

/// Run the command-line front end. Returns the process exit code; the app
/// itself only starts when there are no arguments.
pub fn cli(args: &[String]) -> i32 {
    match parse(args) {
        Ok(None) => 0,
        Ok(Some(command)) => match send(&command) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("sash: {e}");
                1
            }
        },
        Err(e) => {
            eprintln!("sash: {e}");
            usage();
            2
        }
    }
}

fn parse(args: &[String]) -> Result<Option<ExternalCommand>, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Ok(None);
    };
    match first {
        "-h" | "--help" | "help" => {
            usage();
            Ok(None)
        }
        "toggle" => Ok(Some(ExternalCommand::Toggle)),
        "settings" => Ok(Some(ExternalCommand::Settings)),
        "new-tab" => Ok(Some(ExternalCommand::NewTab {
            dir: args.get(1).map(|path| resolve(path)),
        })),
        "open" => {
            let path = match args.get(1) {
                Some(path) => resolve(path),
                None => std::env::current_dir().map_err(|e| e.to_string())?,
            };
            Ok(Some(ExternalCommand::Open { path }))
        }
        "run" => {
            let command = args[1..].join(" ");
            if command.trim().is_empty() {
                return Err("run needs a command".into());
            }
            Ok(Some(ExternalCommand::Run { command, dir: None }))
        }
        other
            if other.starts_with('/')
                || other.starts_with('.')
                || other.starts_with('~')
                || std::path::Path::new(other).exists() =>
        {
            Ok(Some(ExternalCommand::Open {
                path: resolve(other),
            }))
        }
        other => Err(format!("unknown command: {other}")),
    }
}

/// Expand a leading tilde and make a path absolute against the caller directory.
/// The app may be launched from Finder, where a relative path means elsewhere.
fn resolve(path: &str) -> PathBuf {
    let expanded = if path == "~" {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
    } else if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(path)
    };
    let absolute = if expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&expanded))
            .unwrap_or(expanded)
    };
    absolute.canonicalize().unwrap_or(absolute)
}

pub fn usage() {
    println!(
        "usage: sash [toggle|settings|new-tab [dir]|open [path]|run <command...>]\n\
         \n\
         With no arguments, starts the menu-bar app. Otherwise sends the command\n\
         to the instance that is already running."
    );
}

/// App startup: make sure the token exists before the listener is installed.
pub fn ensure_token() -> Result<String, String> {
    let dir = Config::dir();
    create_private_dir(&dir)?;
    if let Some(token) = read_token() {
        return Ok(token);
    }
    let token = random_token()?;
    let path = dir.join("ipc-token");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut file) => {
                if let Err(e) = file.write_all(format!("{token}\n").as_bytes()) {
                    let _ = std::fs::remove_file(&path);
                    return Err(format!("could not write {}: {e}", path.display()));
                }
            }
            // Another launch won the race; use its token.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return read_token().ok_or_else(|| format!("could not read {}", path.display()));
            }
            Err(e) => return Err(format!("could not create {}: {e}", path.display())),
        }
    }
    #[cfg(not(unix))]
    std::fs::write(&path, format!("{token}\n"))
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(token)
}

/// The config directory holds the token and the socket, so it is 0700.
fn create_private_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        if dir.is_absolute() {
            restrict(dir, 0o700);
        }
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    Ok(())
}

fn read_token() -> Option<String> {
    let text = std::fs::read_to_string(Config::dir().join("ipc-token")).ok()?;
    let token = text.trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("could not read random bytes: {e}"))?;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    Ok(out)
}

#[cfg(unix)]
fn socket_path() -> PathBuf {
    Config::dir().join("ipc.sock")
}

#[cfg(unix)]
fn no_running() -> String {
    "no running Sash (launch it once first)".to_string()
}

/// Send one command and wait for the running app to acknowledge it.
fn send(command: &ExternalCommand) -> Result<(), String> {
    #[cfg(unix)]
    {
        let token = read_token().ok_or_else(no_running)?;
        match request(&socket_path(), &token, command)? {
            reply if reply == "ok" => Ok(()),
            reply => Err(format!("Sash refused the command: {reply}")),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = command;
        Err("sash commands are not available on Windows yet".into())
    }
}

/// A second GUI launch hands a reveal to the running instance and exits.
pub fn forward_second_launch() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        if read_token().is_none() || UnixStream::connect(socket_path()).is_err() {
            return false;
        }
        let _ = send(&ExternalCommand::Toggle);
        true
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Remove the socket on a clean quit. A crash leaves it for the next launch.
pub fn cleanup() {
    #[cfg(unix)]
    let _ = std::fs::remove_file(socket_path());
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(unix)]
fn request(path: &Path, token: &str, command: &ExternalCommand) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let mut stream = UnixStream::connect(path).map_err(|_| no_running())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let payload = serde_json::to_string(&Outgoing { token, command }).map_err(|e| e.to_string())?;
    stream
        .write_all(payload.as_bytes())
        .and_then(|()| stream.write_all(b"\n"))
        .map_err(|e| format!("could not send the command: {e}"))?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|e| format!("Sash did not answer: {e}"))?;
    let reply = reply.trim();
    if reply.is_empty() {
        return Err("Sash closed the connection without answering".into());
    }
    Ok(reply.to_string())
}

/// Listen for commands from a second launch. Called once from the app's setup.
#[cfg(unix)]
pub fn listen() {
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::OnceLock;

    static LISTENING: OnceLock<()> = OnceLock::new();
    if LISTENING.set(()).is_err() {
        return;
    }
    let Some(handle) = crate::handle() else {
        return;
    };
    let Some(token) = read_token() else {
        return;
    };
    let path = socket_path();
    // sun_path is 104 bytes on macOS; leave room for the trailing NUL.
    if path.as_os_str().len() > 100 {
        eprintln!(
            "sash: IPC socket path is too long ({}); external commands disabled",
            path.display()
        );
        return;
    }
    // A crashed instance leaves the file behind, but a live one answers.
    if UnixStream::connect(&path).is_ok() {
        eprintln!("sash: another instance owns {}", path.display());
        return;
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("sash: could not listen on {}: {e}", path.display());
            return;
        }
    };
    restrict(&path, 0o600);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let handle = handle.clone();
            let token = token.clone();
            std::thread::spawn(move || serve(stream, &handle, &token));
        }
    });
}

/// Check one request line against the token before anything in it reaches the
/// app. A wrong token and a malformed line get different replies so a client can
/// tell a stale token from a bug, but neither touches the UI thread.
#[cfg(unix)]
fn admit(line: &str, token: &str) -> Result<ExternalCommand, &'static str> {
    match serde_json::from_str::<Incoming>(line) {
        Ok(incoming) if !token.is_empty() && incoming.token == token => Ok(incoming.command),
        Ok(_) => Err("denied"),
        Err(_) => Err("bad request"),
    }
}

#[cfg(unix)]
fn serve(
    mut stream: std::os::unix::net::UnixStream,
    handle: &crate::AppHandle<crate::app::Sash>,
    token: &str,
) {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::mpsc;
    use std::time::Duration;

    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    let reply = match BufReader::new(&stream).read_line(&mut line) {
        Ok(0) | Err(_) => return,
        Ok(_) => match admit(&line, token) {
            Ok(command) => {
                let (done, wait) = mpsc::channel();
                handle.update(move |sash, tx| {
                    sash.handle_external(command, tx);
                    let _ = done.send(());
                });
                match wait.recv_timeout(Duration::from_secs(5)) {
                    Ok(()) => "ok".to_string(),
                    Err(_) => "timeout".to_string(),
                }
            }
            Err(refusal) => refusal.to_string(),
        },
    };
    let _ = stream.write_all(format!("{reply}\n").as_bytes());
}

#[cfg(not(unix))]
pub fn listen() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn rune_tooling_flags_do_not_become_client_commands() {
        assert!(!wants_cli(&args(&["--snap", "out.png"])));
        assert!(!wants_cli(&args(&["--script", "demo.json"])));
        assert!(!wants_cli(&args(&["-psn_0_123"])));
        assert!(wants_cli(&args(&["open", "."])));
        assert!(wants_cli(&args(&["--help"])));
        assert!(!wants_cli(&[]));
    }

    #[test]
    fn only_a_plain_launch_is_a_second_launch() {
        assert!(is_second_launch(&[]));
        assert!(is_second_launch(&args(&["-psn_0_123"])));
        assert!(!is_second_launch(&args(&["--snap", "out.png"])));
        assert!(!is_second_launch(&args(&["open", "."])));
    }

    #[test]
    fn bare_paths_open_a_tab() {
        let command = parse(&args(&["./somewhere"])).unwrap().unwrap();
        assert!(matches!(command, ExternalCommand::Open { path } if path.is_absolute()));
    }

    #[test]
    fn run_joins_its_arguments() {
        let command = parse(&args(&["run", "make", "test"])).unwrap().unwrap();
        assert!(matches!(command, ExternalCommand::Run { command, .. } if command == "make test"));
    }

    #[test]
    fn an_unknown_word_is_an_error() {
        assert!(parse(&args(&["frobnicate"])).is_err());
    }

    #[test]
    fn an_empty_run_is_an_error() {
        assert!(parse(&args(&["run"])).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_request_with_any_other_token_is_refused() {
        let line = r#"{"token":"right","command":{"action":"toggle"}}"#;
        assert!(matches!(admit(line, "right"), Ok(ExternalCommand::Toggle)));
        assert_eq!(admit(line, "wrong").err(), Some("denied"));
        assert_eq!(admit(line, "").err(), Some("denied"));
        assert_eq!(admit("not json", "right").err(), Some("bad request"));
    }

    #[cfg(unix)]
    #[test]
    fn a_request_carries_the_token_and_waits_for_the_answer() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let dir = std::env::temp_dir().join(format!("sash-ipc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ipc.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let incoming: Incoming = serde_json::from_str(&line).unwrap();
            assert_eq!(incoming.token, "secret");
            assert!(matches!(incoming.command, ExternalCommand::Toggle));
            stream.write_all(b"ok\n").unwrap();
        });
        assert_eq!(
            request(&path, "secret", &ExternalCommand::Toggle),
            Ok("ok".into())
        );
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_dead_socket_says_no_running_sash() {
        let dir = std::env::temp_dir().join(format!("sash-ipc-dead-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let error = request(
            &dir.join("missing.sock"),
            "secret",
            &ExternalCommand::Toggle,
        )
        .unwrap_err();
        assert!(error.contains("no running Sash"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
