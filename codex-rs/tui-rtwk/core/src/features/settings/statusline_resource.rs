//! Validation of an MCP status-line resource response (oracle `chatwidget/statusline_reader/resource.rs`).

use codex_app_server_protocol::McpResourceContent;

/// Failure classifying an invalid MCP status-line resource read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadIssue {
    Envelope,
    Uri,
    Mime,
    Tree,
}

/// Decoded nullable status-line UI tree payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiTree(pub Option<serde_json::Value>);

/// Validates that `contents` holds exactly one JSON text resource matching `uri`, and parses
/// its body as a bounded JSON UI tree (or `null` for an empty footer).
pub fn decode_tree(uri: &str, contents: &[McpResourceContent]) -> Result<UiTree, ReadIssue> {
    let [
        McpResourceContent::Text {
            uri: returned_uri,
            mime_type,
            text,
            ..
        },
    ] = contents
    else {
        return Err(ReadIssue::Envelope);
    };
    if uri != returned_uri {
        return Err(ReadIssue::Uri);
    }
    let media_type = mime_type
        .as_deref()
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default();
    if !media_type.trim().eq_ignore_ascii_case("application/json") {
        return Err(ReadIssue::Mime);
    }
    let parsed: serde_json::Value = serde_json::from_str(text).map_err(|_| ReadIssue::Tree)?;
    if parsed.is_null() {
        Ok(UiTree(None))
    } else if parsed.is_object() || parsed.is_string() {
        Ok(UiTree(Some(parsed)))
    } else {
        Err(ReadIssue::Tree)
    }
}
