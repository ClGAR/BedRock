use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::json;

#[test]
fn stdio_jsonrpc_initialize_and_tools_list_smoke() {
    let dir = tempfile::tempdir().expect("tempdir");
    let exe = env!("CARGO_BIN_EXE_bedrock-mcp");
    let mut child = Command::new(exe)
        .arg(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn bedrock-mcp");

    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let mut reader = BufReader::new(stdout);

    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "test-client", "version": "0.1.0" }
        }
    });
    writeln!(stdin, "{init}").expect("write init");
    stdin.flush().expect("flush init");

    let mut init_line = String::new();
    reader.read_line(&mut init_line).expect("read init resp");
    let init_val: serde_json::Value =
        serde_json::from_str(&init_line).expect("valid json init resp");
    assert_eq!(init_val["id"], 1);
    assert!(init_val["result"].is_object());

    let initialized = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    });
    writeln!(stdin, "{initialized}").expect("write initialized");
    stdin.flush().expect("flush initialized");

    let list_tools = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": {}
    });
    writeln!(stdin, "{list_tools}").expect("write tools/list");
    stdin.flush().expect("flush tools/list");

    let mut tools_line = String::new();
    reader.read_line(&mut tools_line).expect("read tools resp");
    let tools_val: serde_json::Value =
        serde_json::from_str(&tools_line).expect("valid json tools resp");
    assert_eq!(tools_val["id"], 2);
    let tools = tools_val["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(tools.len(), 21, "expected 21 MCP tools, got {tools:?}");

    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in [
        "vault_list_notes",
        "vault_search",
        "vault_search_properties",
        "vault_sync_status",
        "vault_read_note",
        "vault_read_section",
        "vault_list_category",
        "vault_suggest_skills",
        "vault_organize_look",
        "vault_organize_propose",
        "vault_list_skills",
        "vault_read_skill",
        "vault_write_note",
        "vault_get_graph",
        "vault_get_daily_note",
        "vault_append_daily_note",
        "vault_list_boards",
        "vault_mutate_board",
        "vault_memory_read",
        "vault_memory_write",
        "vault_restore_snapshot",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }

    drop(stdin);
    let status = child.wait().expect("wait child");
    assert!(status.success(), "child exited with {status}");
}
