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
