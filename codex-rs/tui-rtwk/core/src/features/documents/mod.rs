//! Read-only previews of the files a conversation names (oracle `app/sidebar_document.rs`,
//! `app_server_session/fs.rs`). A reader that shows one file holds its `Source` as an interest;
//! the first reader asks the server, in order and for the thread that names the file:
//!
//! 1. `thread/read` for the workspace of the thread (its primary environment, which must be on
//!    the server's own host), and the file resolved under it;
//! 2. `thread/read` again: the workspace still resolves the file to the same path;
//! 3. `fs/readFile` of the resolved path;
//! 4. `thread/read` once more: the workspace did not move while the bytes were read.
//!
//! Each step is asked of the thread's own backend and carries the source, the generation of the
//! read and the path it resolved, so an answer for a read that was dropped, started again or
//! left behind by a lost connection never reaches another reader. The words of an error, the
//! pane and what the reader draws are the UI's (`src/features/documents/`).

mod target;

use std::collections::BTreeMap;
use std::sync::Arc;

use codex_app_server_protocol::{ClientRequest, FsReadFileParams, RequestId, ThreadReadParams};
use serde::Deserialize;

use super::{AppCx, Connection};
use crate::ids::ThreadId;
use crate::rpc::RpcError;

pub use target::{Destination, File, Location, absolute, is_markdown, supports_image};

/// The marker type of the feature.
pub struct Documents;

/// The environment of a server's own host (oracle `codex_exec_server::LOCAL_ENVIRONMENT_ID`).
const LOCAL_ENVIRONMENT: &str = "local";

/// Which read a reader wants: the file as the conversation wrote it, for the thread that named
/// it. `nonce` tells the readers of one path apart, so a failed file asked for again is a new
/// read; `image` is whether the reader draws the file as a picture.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Source {
    pub thread: ThreadId,
    pub path: String,
    pub image: bool,
    pub nonce: u64,
}

/// What the reader of a source has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Load {
    Loading,
    Failed { path: Option<String>, fail: Fail },
    Text { path: String, text: Arc<str> },
    Image { path: String, bytes: Arc<[u8]> },
}

/// Why a file did not open. The words are the UI's; `Server` carries the ones the server gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    NotFound,
    Denied,
    /// The server's own message of a refusal.
    Server(String),
    /// The thread has no workspace on the server's own host (none, or a remote one).
    NoWorkspace,
    /// The workspace is on a Windows host.
    WindowsHost,
    /// The path the conversation wrote does not resolve on the host.
    NoHostPath,
    /// The workspace moved while the file was being read.
    Changed,
    /// The connection the read was asked of went.
    Connection,
    /// The server answered another request than the one asked.
    Mismatch,
    NotUtf8,
    NotText,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    generation: u64,
    load: Load,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    reads: BTreeMap<Source, Entry>,
    generation: u64,
}

impl State {
    /// What the reader of `source` has; `Loading` for one the feature does not hold.
    pub fn load(&self, source: &Source) -> &Load {
        self.reads
            .get(source)
            .map_or(&Load::Loading, |entry| &entry.load)
    }
}

/// The server's answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The primary workspace directory when the thread runs on the server's own host.
    Workspace(Option<String>),
    Bytes(Arc<[u8]>),
}

/// The step of a read an answer belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Resolve,
    Verify {
        resolved: String,
        cwd: String,
    },
    Read {
        resolved: String,
        cwd: String,
    },
    Recheck {
        resolved: String,
        cwd: String,
        bytes: Arc<[u8]>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ctx {
    source: Source,
    generation: u64,
    step: Step,
}

/// A body the server answered with, as base64.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileBody {
    data_base64: String,
}

#[derive(Deserialize)]
struct ThreadBody {
    thread: Environments,
}

#[derive(Deserialize)]
struct Environments {
    environments: Option<Vec<Environment>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Environment {
    environment_id: String,
    cwd: String,
}

/// Only the environments of a `thread/read` answer are read: its other paths belong to the
/// server's host and may not parse here (oracle `preview_workspace`).
fn workspace_of(result: serde_json::Value) -> Result<Option<String>, RpcError> {
    let body: ThreadBody =
        serde_json::from_value(result).map_err(|error| RpcError::Malformed(error.to_string()))?;
    let environments = body.thread.environments.unwrap_or_default();
    let local = !environments.is_empty()
        && environments
            .iter()
            .all(|environment| environment.environment_id == LOCAL_ENVIRONMENT);
    Ok(environments
        .into_iter()
        .next()
        .filter(|_| local)
        .map(|primary| primary.cwd))
}

fn bytes_of(result: serde_json::Value) -> Result<Arc<[u8]>, RpcError> {
    let body: FileBody =
        serde_json::from_value(result).map_err(|error| RpcError::Malformed(error.to_string()))?;
    base64(&body.data_base64)
        .map(Arc::from)
        // The field that is not base64, as serde names a field of an answer that does not parse.
        .ok_or_else(|| RpcError::Malformed("dataBase64".to_owned()))
}

/// Standard base64 with padding, as `fs/readFile` answers.
fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut bits = 0u32;
    let mut count = 0u8;
    let mut padding = 0usize;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            _ => return None,
        };
        if padding > 0 {
            return None;
        }
        bits = (bits << 6) | u32::from(value);
        count += 1;
        if count == 4 {
            out.extend([(bits >> 16) as u8, (bits >> 8) as u8, bits as u8]);
            bits = 0;
            count = 0;
        }
    }
    match (count, padding) {
        (0, 0..=2) => {}
        (2, 0 | 2) => out.push((bits >> 4) as u8),
        (3, 0 | 1) => out.extend([(bits >> 10) as u8, (bits >> 2) as u8]),
        _ => return None,
    }
    Some(out)
}

/// The path of a request, as the protocol takes it: an absolute one.
fn file_params(path: &str) -> Option<FsReadFileParams> {
    serde_json::from_value(serde_json::json!({ "path": path })).ok()
}

crate::rpc_list! {
    /// The two asks of a read.
    pub enum Command => Reply, request thread: &ThreadId;
    /// `thread/read` without the turns: the thread's environments.
    Workspace, Self::Workspace
        => ThreadRead(ThreadReadParams { thread_id: thread.to_string(), include_turns: false })
        -> Option<String> as workspace_of, |workspace| Reply::Workspace(workspace);
    /// `fs/readFile` of an absolute path on the server's host.
    Read(FsReadFileParams), Self::Read(params)
        => FsReadFile(params.clone())
        -> Arc<[u8]> as bytes_of, |bytes| Reply::Bytes(bytes);
}

/// A refusal as a failure: the server's message, or the mismatch of an answer.
fn refusal(error: &RpcError) -> Fail {
    match error {
        // the answer the app writes for a request of the connection that went
        RpcError::Remote(message) if message == crate::app::CONNECTION_LOST => Fail::Connection,
        RpcError::Remote(message) | RpcError::Malformed(message) | RpcError::Prepare(message) => {
            Fail::Server(message.clone())
        }
        RpcError::Mismatch => Fail::Mismatch,
        RpcError::Provider(error) => Fail::Server(format!("{error:?}")),
    }
}

/// How the server's refusal of `fs/readFile` reads (oracle `open_error::lines`): the OS message
/// without its `(os error N)` tail.
fn read_failure(error: &RpcError) -> Fail {
    let Fail::Server(message) = refusal(error) else {
        return refusal(error);
    };
    let reason = message
        .split_once(" (os error ")
        .map_or(message.as_str(), |(reason, _)| reason);
    match reason {
        "No such file or directory"
        | "The system cannot find the file specified."
        | "The system cannot find the path specified." => Fail::NotFound,
        "Permission denied" | "Operation not permitted" | "Access is denied." => Fail::Denied,
        _ => Fail::Server(message),
    }
}

/// Text a preview shows (oracle `preview_text`).
fn text_of(bytes: &[u8]) -> Result<Arc<str>, Fail> {
    let text = std::str::from_utf8(bytes).map_err(|_| Fail::NotUtf8)?;
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\t' | '\n' | '\r'))
    {
        return Err(Fail::NotText);
    }
    Ok(Arc::from(text))
}

/// Whether the bytes begin as one of the pictures the reader draws.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

/// What the bytes of the resolved file are: a picture where the reader draws one and they begin
/// as one, else text.
fn loaded(source: &Source, resolved: String, bytes: Arc<[u8]>) -> Load {
    if source.image && is_picture(&bytes) {
        return Load::Image {
            path: resolved,
            bytes,
        };
    }
    match text_of(&bytes) {
        Ok(text) => Load::Text {
            path: resolved,
            text,
        },
        Err(fail) => Load::Failed {
            path: Some(resolved),
            fail,
        },
    }
}

fn ask(command: Command, source: &Source, generation: u64, step: Step, cx: &mut AppCx<'_>) {
    let ctx = Ctx {
        source: source.clone(),
        generation,
        step,
    };
    cx.ask(Some(&source.thread), command, ctx);
}

fn failed(entry: &mut Entry, path: Option<String>, fail: Fail) {
    entry.load = Load::Failed { path, fail };
}

feature! {
    impl Feature for Documents {
        const NAME: &'static str = "documents";
        type State = State;
        type Command = Command;
        type Reply = Reply;
        type Ctx = Ctx;
        type Interest = Source;
        {
            fn on_interest(state: &mut State, source: &Source, open: bool, cx: &mut AppCx<'_>) {
                if !open {
                    state.reads.remove(source);
                    return;
                }
                if state.reads.contains_key(source) || cx.view().thread(&source.thread).is_none() {
                    return;
                }
                state.generation = state.generation.wrapping_add(1);
                let generation = state.generation;
                state.reads.insert(source.clone(), Entry { generation, load: Load::Loading });
                ask(Command::Workspace, source, generation, Step::Resolve, cx);
            }

            fn on_connection(state: &mut State, connection: Connection, _cx: &mut AppCx<'_>) {
                // An answer asked of the connection that went is not coming: the reader says so
                // and the user opens the file again.
                if connection == Connection::Up {
                    return;
                }
                for entry in state.reads.values_mut() {
                    if entry.load == Load::Loading {
                        failed(entry, None, Fail::Connection);
                    }
                }
            }

            fn answered(
                state: &mut State,
                ctx: Ctx,
                result: Result<Reply, RpcError>,
                cx: &mut AppCx<'_>,
            ) {
                let Ctx { source, generation, step } = ctx;
                let Some(entry) = state.reads.get_mut(&source) else { return };
                if entry.generation != generation || entry.load != Load::Loading {
                    return;
                }
                if cx.view().thread(&source.thread).is_none() {
                    state.reads.remove(&source);
                    return;
                }
                let reply = match result {
                    Ok(reply) => reply,
                    Err(error) => {
                        let (path, fail) = match &step {
                            Step::Read { resolved, .. } => (Some(resolved.clone()), read_failure(&error)),
                            Step::Verify { resolved, .. } | Step::Recheck { resolved, .. } => {
                                (Some(resolved.clone()), refusal(&error))
                            }
                            Step::Resolve => (None, refusal(&error)),
                        };
                        failed(entry, path, fail);
                        return;
                    }
                };
                match (step, reply) {
                    (Step::Resolve, Reply::Workspace(workspace)) => {
                        let Some(cwd) = workspace else {
                            failed(entry, None, Fail::NoWorkspace);
                            return;
                        };
                        if !cwd.starts_with('/') {
                            failed(entry, None, Fail::WindowsHost);
                            return;
                        }
                        let Some(resolved) = absolute(&source.path, &cwd) else {
                            failed(entry, None, Fail::NoHostPath);
                            return;
                        };
                        ask(Command::Workspace, &source, generation, Step::Verify { resolved, cwd }, cx);
                    }
                    (Step::Verify { resolved, cwd }, Reply::Workspace(workspace)) => {
                        let now = workspace.filter(|now| *now == cwd);
                        if now.is_none() || absolute(&source.path, &cwd).as_deref() != Some(resolved.as_str()) {
                            failed(entry, Some(resolved), Fail::Changed);
                            return;
                        }
                        let Some(params) = file_params(&resolved) else {
                            failed(entry, Some(resolved), Fail::NoHostPath);
                            return;
                        };
                        ask(Command::Read(params), &source, generation, Step::Read { resolved, cwd }, cx);
                    }
                    (Step::Read { resolved, cwd }, Reply::Bytes(bytes)) => {
                        ask(
                            Command::Workspace,
                            &source,
                            generation,
                            Step::Recheck { resolved, cwd, bytes },
                            cx,
                        );
                    }
                    (Step::Recheck { resolved, cwd, bytes }, Reply::Workspace(workspace)) => {
                        entry.load = if workspace.as_deref() == Some(cwd.as_str()) {
                            loaded(&source, resolved, bytes)
                        } else {
                            Load::Failed { path: Some(resolved), fail: Fail::Changed }
                        };
                    }
                    (_, _) => failed(entry, None, Fail::Mismatch),
                }
            }

            fn wire(command: &Command, thread: &ThreadId, id: RequestId) -> ClientRequest {
                command.request(thread, id)
            }

            fn decode(command: &Command, result: serde_json::Value) -> Result<Reply, RpcError> {
                command.reply(result)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_reads_the_padded_alphabet_and_nothing_else() {
        assert_eq!(base64("aGVsbG8=").as_deref(), Some(&b"hello"[..]));
        assert_eq!(base64("aGk=").as_deref(), Some(&b"hi"[..]));
        assert_eq!(base64("aA==").as_deref(), Some(&b"h"[..]));
        assert_eq!(base64("").as_deref(), Some(&b""[..]));
        assert_eq!(base64("a").as_deref(), None);
        assert_eq!(base64("a=GV").as_deref(), None);
        assert_eq!(base64("aG!k").as_deref(), None);
    }

    #[test]
    fn only_a_workspace_on_the_servers_own_host_opens_files() {
        let local = serde_json::json!({"thread": {"environments": [
            {"environmentId": "local", "cwd": "/w", "runtimeWorkspaceRoots": []}], "cwd": 4}});
        assert_eq!(workspace_of(local).ok().flatten().as_deref(), Some("/w"));
        let mixed = serde_json::json!({"thread": {"environments": [
            {"environmentId": "local", "cwd": "/w"}, {"environmentId": "remote", "cwd": "/r"}]}});
        assert_eq!(workspace_of(mixed).ok().flatten(), None);
        let unknown = serde_json::json!({"thread": {"environments": null}});
        assert_eq!(workspace_of(unknown).ok().flatten(), None);
    }

    #[test]
    fn a_read_failure_is_told_by_the_os_message() {
        let remote = |text: &str| RpcError::Remote(text.to_owned());
        assert_eq!(
            read_failure(&remote("No such file or directory (os error 2)")),
            Fail::NotFound
        );
        assert_eq!(
            read_failure(&remote("Permission denied (os error 13)")),
            Fail::Denied
        );
        assert_eq!(
            read_failure(&remote("boom")),
            Fail::Server("boom".to_owned())
        );
    }

    #[test]
    fn bytes_become_a_picture_or_text_or_a_failure() {
        let source = |image| Source {
            thread: ThreadId::new("t"),
            path: "a".into(),
            image,
            nonce: 1,
        };
        let png: Arc<[u8]> = Arc::from(&b"\x89PNG\r\n\x1a\nrest"[..]);
        assert!(matches!(
            loaded(&source(true), "/w/a.png".into(), png.clone()),
            Load::Image { .. }
        ));
        assert!(matches!(
            loaded(&source(false), "/w/a".into(), Arc::from(&b"text\n"[..])),
            Load::Text { .. }
        ));
        assert!(matches!(
            loaded(&source(false), "/w/a".into(), png),
            Load::Failed { .. }
        ));
    }
}
