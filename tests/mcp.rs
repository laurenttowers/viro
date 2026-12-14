mod common;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn stdio_links_refresh_and_boundaries() {
    let fixture = common::Fixture::new();
    let dir = &fixture.0;
    for folder in ["one", "two", ".private"] {
        fs::create_dir(dir.join(folder)).unwrap()
    }
    for (name,body) in [("one/A.md","---\ntags: [demo]\n---\nHello (not in Orin)\n\n[[INDEX]] [[INDEX|again]] ![[image.png]] [[missing]]"),("one/INDEX.md","[[A]]"),("two/INDEX.md",""),(".private/Secret.md","[[A]]"),("image.png","")]{
 fs::write(dir.join(name),body).unwrap();
 }
    let mut child = Command::new(env!("CARGO_BIN_EXE_viro-mcp"))
        // Re-read contents on every call so the restored-timestamp edit below is seen.
        .env("VIRO_MCP_VERIFY_SECONDS", "0")
        .arg("--space")
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    {
        let mut send = |request: Value| {
            writeln!(input, "{request}").unwrap();
            input.flush().unwrap();
            if request.get("id").is_none() {
                return Value::Null;
            }
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            let response: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(response["id"], request["id"]);
            response
        };
        let init = send(
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"test","version":"1"},"capabilities":{}}}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        let list = send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 2);
        let mut call = |name: &str, arguments: Value| {
            send(
                json!({"jsonrpc":"2.0","id":"request","method":"tools/call","params":{"name":name,"arguments":arguments}}),
            )
        };
        let response = call("get_note", json!({"note":"a"}));
        let note = &response["result"]["structuredContent"];
        assert_eq!(note["tags"], json!(["demo"]));
        assert!(note["obsidian_uri"].as_str().is_some_and(|uri| uri
            .starts_with("obsidian://open?")
            && uri.ends_with("&file=one%2FA")));
        assert_eq!(note["not_in_orin_count"], 1);
        assert_eq!(note["incoming_count"], 1);
        assert_eq!(note["outgoing_count"], 3);
        assert_eq!(note["outgoing"][0]["path"], "one/INDEX.md");
        assert_eq!(note["outgoing"][0]["occurrences"], 2);
        assert_eq!(note["outgoing"][1]["kind"], "attachment");
        assert_eq!(note["outgoing"][2]["kind"], "unresolved");
        assert_eq!(
            call("get_note", json!({"note":"INDEX"}))["result"]["structuredContent"]["candidates"],
            json!(["one/INDEX.md", "two/INDEX.md"])
        );
        assert_eq!(
            call(
                "search_notes",
                json!({"query":"INDEX","limit":1,"offset":1})
            )["result"]["structuredContent"]["matches"][0]["path"],
            "two/INDEX.md"
        );
        assert_eq!(
            call("get_note", json!({"note":"../Secret"}))["result"]["isError"],
            true
        );
        assert_eq!(
            call("get_note", json!({"note":"A","vault":"elsewhere"}))["error"]["code"],
            -32602
        );
        fs::write(dir.join("one/INDEX.md"), "removed backlink").unwrap();
        let changed = call(
            "get_note",
            json!({"note":"one/A.md","include_preview":false}),
        );
        let data = &changed["result"]["structuredContent"];
        assert_eq!(data["incoming_count"], 0);
        assert!(data.get("preview").is_none());
        let path = dir.join("one/INDEX.md");
        let stamp = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "[[A]]           ").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().len(),
            "removed backlink".len() as u64
        );
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        // Not UTF-8: indexed as Windows-1252 rather than dropped with a warning.
        fs::write(dir.join("invalid.md"), [0x93, b'q', 0x94]).unwrap();
        let result = call("get_note", json!({"note":"one/A.md"}));
        let data = &result["result"]["structuredContent"];
        assert!(data.get("index_warnings").is_none());
        assert_eq!(data["incoming_count"], 1);
        fs::write(dir.join("invalid.md"), "repaired").unwrap();
        assert_eq!(
            call("get_note", json!({"note":"invalid"}))["result"]["isError"],
            false
        );
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn explicit_paths_require_exact_match_and_incomplete_index_withholds_stale_results() {
    let fixture = common::Fixture::new();
    let dir = &fixture.0;
    fs::create_dir_all(dir.join("one")).unwrap();
    fs::create_dir_all(dir.join("archive/one")).unwrap();
    fs::write(dir.join("one/A.md"), "primary").unwrap();
    fs::write(dir.join("archive/one/A.md"), "archived").unwrap();
    fs::write(dir.join("Locked.md"), "readable").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_viro-mcp"))
        .env("VIRO_MCP_VERIFY_SECONDS", "300")
        .arg("--space")
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    {
        let mut call = |name: &str, arguments: Value| {
            let req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}});
            writeln!(input, "{req}").unwrap();
            input.flush().unwrap();
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        };

        // Exact path matches one/A.md before deletion.
        let hit = call("get_note", json!({"note":"one/A.md"}));
        assert_eq!(hit["result"]["isError"], false);
        assert_eq!(hit["result"]["structuredContent"]["path"], "one/A.md");

        // Deleting one/A.md must NOT let explicit paths fall back to archive/one/A.md.
        fs::remove_file(dir.join("one/A.md")).unwrap();
        for missing in ["one/A.md", "one/A", "A.md"] {
            let res = call("get_note", json!({"note":missing}));
            assert_eq!(
                res["result"]["isError"], true,
                "expected miss for {missing}"
            );
        }
        // Unqualified title lookup still resolves the unique remaining note.
        let by_title = call("get_note", json!({"note":"A"}));
        assert_eq!(by_title["result"]["isError"], false);
        assert_eq!(
            by_title["result"]["structuredContent"]["path"],
            "archive/one/A.md"
        );

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;

            // Change archive/one/A.md while keeping its timestamp and lock Locked.md
            // so the refresh scan is incomplete.
            let target = dir.join("archive/one/A.md");
            let stamp = fs::metadata(&target).unwrap().modified().unwrap();
            fs::write(&target, "updated!").unwrap();
            fs::File::options()
                .write(true)
                .open(&target)
                .unwrap()
                .set_modified(stamp)
                .unwrap();

            let locked_path = dir.join("Locked.md");
            // Trigger a metadata change on Locked.md then hold an exclusive lock.
            fs::write(&locked_path, "changed-before-lock").unwrap();
            let lock = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&locked_path)
                .unwrap();

            // Incomplete scan must withhold stale content and search results.
            let withheld_get = call("get_note", json!({"note":"archive/one/A.md"}));
            assert_eq!(withheld_get["result"]["isError"], true);
            let withheld_search = call("search_notes", json!({"query":"A"}));
            assert_eq!(withheld_search["result"]["isError"], true);

            // Releasing the lock allows verified recovery, which picks up the restored-timestamp edit.
            drop(lock);
            let recovered = call("get_note", json!({"note":"archive/one/A.md"}));
            assert_eq!(recovered["result"]["isError"], false);
            assert_eq!(
                recovered["result"]["structuredContent"]["preview"],
                "updated!"
            );
        }
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn oversized_requests_fail_cleanly_and_high_degree_links_paginate() {
    let fixture = common::Fixture::new();
    let dir = &fixture.0;
    let total_links = 125usize;
    let mut hub_body = String::new();
    for i in 0..total_links {
        let name = format!("Target{i:03}");
        hub_body.push_str(&format!("[[{name}]] "));
        fs::write(dir.join(format!("{name}.md")), "[[Hub]]").unwrap();
    }
    fs::write(dir.join("Hub.md"), hub_body).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_viro-mcp"))
        .env("VIRO_MCP_VERIFY_SECONDS", "300")
        .arg("--space")
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    {
        // Send a >1 MiB single-line request without OOMing the server.
        let huge = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":"{}"}}"#,
            "x".repeat(1024 * 1024 + 128)
        );
        writeln!(input, "{huge}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let err: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(err["error"]["code"], -32600);

        // Next valid request is processed cleanly after draining the oversized frame.
        let mut send = |req: Value| {
            writeln!(input, "{req}").unwrap();
            input.flush().unwrap();
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        };
        let pong = send(json!({"jsonrpc":"2.0","id":2,"method":"ping"}));
        assert_eq!(pong["id"], 2);
        assert_eq!(pong["result"], json!({}));

        // Default get_note bounds links to 100 while reporting exact totals.
        let page1 = send(json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {"name": "get_note", "arguments": {"note": "Hub", "include_preview": false}}
        }));
        let sc1 = &page1["result"]["structuredContent"];
        assert_eq!(sc1["incoming_total"], total_links);
        assert_eq!(sc1["outgoing_total"], total_links);
        assert_eq!(sc1["incoming_count"], total_links);
        assert_eq!(sc1["outgoing_count"], total_links);
        assert_eq!(sc1["incoming"].as_array().unwrap().len(), 100);
        assert_eq!(sc1["outgoing"].as_array().unwrap().len(), 100);
        assert_eq!(sc1["incoming_truncated"], true);
        assert_eq!(sc1["outgoing_truncated"], true);

        // Fetch remaining page deterministically.
        let page2 = send(json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "get_note",
                "arguments": {
                    "note": "Hub",
                    "include_preview": false,
                    "links_limit": 50,
                    "links_offset": 100
                }
            }
        }));
        let sc2 = &page2["result"]["structuredContent"];
        assert_eq!(sc2["incoming"].as_array().unwrap().len(), 25);
        assert_eq!(sc2["outgoing"].as_array().unwrap().len(), 25);
        assert_eq!(sc2["incoming_truncated"], false);
        assert_eq!(sc2["outgoing_truncated"], false);
        assert_ne!(sc1["outgoing"][0]["path"], sc2["outgoing"][0]["path"]);

        // Out-of-range pagination bounds return JSON-RPC -32602.
        for bad in [0, 501] {
            let res = send(json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {"name": "get_note", "arguments": {"note": "Hub", "links_limit": bad}}
            }));
            assert_eq!(res["error"]["code"], -32602, "links_limit={bad}");
        }
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}
