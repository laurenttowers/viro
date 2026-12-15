use super::runtime::TEST_CALL_BUDGET;
use super::*;
use serde_json::json;
const RAW: &str = include_str!("../../../../examples/plugins/vault-pulse/manifest.json");
pub(super) struct Temp(pub(super) PathBuf);
impl Temp {
    pub(super) fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "viro-plugin-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn example(&self, id: &str) -> PathBuf {
        let dir = self.0.join(".viro/plugins").join(id);
        fs::create_dir_all(&dir).unwrap();
        for file in ["manifest.json", "main.lua", "styles.json"] {
            let src = Path::new("examples/plugins").join(id).join(file);
            if src.exists() {
                fs::copy(src, dir.join(file)).unwrap();
            }
        }
        dir
    }
    fn snapshot(&self) -> Snapshot {
        let files = [(
            "First.md".into(),
            crate::parse::File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some(crate::parse::scan("first #demo")),
            },
        )]
        .into_iter()
        .collect();
        Snapshot {
            root: self.0.clone(),
            graph: Arc::new(Graph::build(&files)),
            active: Some(0),
        }
    }
    // Behaviour tests get a generous wall-clock budget so a slow CI runner can't fail them.
    fn run(&self, script: &str, permissions: &[&str]) -> mlua::Result<Vm> {
        let previous = TEST_CALL_BUDGET.with(|b| b.replace(Duration::from_secs(2)));
        let vm = self.run_strict(script, permissions);
        TEST_CALL_BUDGET.with(|b| b.set(previous));
        vm
    }
    // Budget tests run with the production 15 ms budget.
    fn run_strict(&self, script: &str, permissions: &[&str]) -> mlua::Result<Vm> {
        let dir = self.example("vault-pulse");
        let mut p = Package::load(&dir, "vault-pulse").unwrap();
        p.manifest.permissions = permissions.iter().map(|s| s.to_string()).collect();
        p.script = format!("function onload(v) {script} end");
        Vm::new(p, self.snapshot())
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn sandbox_denies_ambient_and_undeclared_access() {
    let t = Temp::new();
    t.run(
        "assert(os == nil and io == nil and require == nil and _G.os == nil and debug == nil)",
        &[],
    )
    .unwrap();
    for call in [
        "v.vault.stats()",
        "v.graph.tags()",
        "v.storage.all()",
        "v.ui.notify('x')",
        "v.navigation.open_view('home')",
        "v.search.run('x')",
        "v.events.on('search',function()end)",
    ] {
        let e = t.run(call, &[]).err().unwrap();
        assert!(e.to_string().contains("permission denied"), "{e}")
    }
}
#[test]
fn runaway_code_and_memory_are_limited() {
    let t = Temp::new();
    let e = t.run_strict("while true do end", &[]).err().unwrap();
    assert!(e.to_string().contains("budget"), "{e}");
    let e = t
        .run("local huge=string.rep('x', 20*1024*1024)", &[])
        .err()
        .unwrap();
    assert!(e.to_string().to_lowercase().contains("memory"), "{e}");
}
#[test]
fn indexed_notes_search_and_settings() {
    let t = Temp::new();
    fs::write(t.0.join("First.md"), "hello").unwrap();
    t.run(
        r#"
 assert(v.vault.stats().notes == 1 and v.vault.list_notes()[1]=='First.md')
 assert(v.vault.active_note()=='First.md' and v.vault.read_note('First.md')=='hello')
 assert(v.graph.orphans()[1]=='First.md' and #v.graph.tags()==1)
 assert(v.search.run('First')[1].title=='First')
 assert(v.settings.get('max_items')==10)
 "#,
        &["vault.read", "graph.read", "search.run"],
    )
    .unwrap();
    for path in [
        "../First.md",
        "C:/secret.md",
        "hidden.md",
        "First.md:secret",
    ] {
        assert!(t
            .run(&format!("v.vault.read_note('{path}')"), &["vault.read"])
            .is_err())
    }
}
#[test]
fn storage_survives_reload_and_rejects_cycles() {
    let t = Temp::new();
    drop(
        t.run(
            "v.storage.set('state',{count=42,items={1,2}})",
            &["storage.private"],
        )
        .unwrap(),
    );
    t.run(
        "assert(v.storage.get('state').count==42 and v.storage.all().state.items[2]==2)",
        &["storage.private"],
    )
    .unwrap();
    assert!(t
        .run(
            "local t={} t.t=t v.storage.set('loop',t)",
            &["storage.private"]
        )
        .is_err());
    assert!(t
        .run(
            "v.storage.set('big',string.rep('x',131073))",
            &["storage.private"]
        )
        .is_err())
}
#[test]
fn validation_and_caps() {
    assert!(Manifest::parse(RAW, Some("other")).is_err());
    for bad in ["a", "con", "..", "viro.x", "ab/c", "A-b", "ab\\c", "ab:cd"] {
        assert!(!id(bad))
    }
    for (k, v) in [
        ("entry", json!("../evil.lua")),
        ("entry", json!("C:evil.lua")),
        ("permissions", json!(["vault.write"])),
        ("version", json!("latest")),
        ("min_viro_version", json!("9.0.0")),
    ] {
        let mut m: Json = serde_json::from_str(RAW).unwrap();
        m[k] = v;
        assert!(Manifest::parse(&m.to_string(), None).is_err())
    }
    for bad in [
        json!({"type":"slider","min":3,"max":1,"default":2}),
        json!({"type":"color","default":"invalid"}),
        json!({"type":"toggle","default":1}),
        json!({"type":"select","options":["a"],"default":"b"}),
    ] {
        let mut m: Json = serde_json::from_str(RAW).unwrap();
        m["settings"][0] = bad;
        m["settings"][0]["id"] = json!("setting");
        m["settings"][0]["label"] = json!("Setting");
        assert!(Manifest::parse(&m.to_string(), None).is_err())
    }
    let t = Temp::new();
    for (file, size) in [
        ("manifest.json", MANIFEST),
        ("main.lua", SCRIPT),
        ("styles.json", STYLE),
        ("data.json", DATA),
    ] {
        let path = t.0.join(file);
        fs::write(&path, vec![b'x'; size as usize + 1]).unwrap();
        assert!(read(&path, size).is_err())
    }
}
#[test]
fn widget_budgets_include_root() {
    let l = Lua::new();
    for (depth, count, ok) in [
        (11, 1, true),
        (12, 1, false),
        (1, 255, true),
        (1, 256, false),
    ] {
        let tree=l.load(format!("local t={{type='text'}} for i=1,{depth} do t={{type='col',children=table.create({count},t)}} end return t")).eval().unwrap();
        assert_eq!(Widget::parse(tree, 1, &mut 256).is_ok(), ok)
    }
    let cycle = l
        .load("local t={type='row'} t.children={t} return t")
        .eval()
        .unwrap();
    assert!(Widget::parse(cycle, 1, &mut 256).is_err())
}
#[test]
fn examples_render_commands_views_and_safe_mode() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    for name in ["vault-pulse", "quick-focus"] {
        let p = Package::load(&t.example(name), name).unwrap();
        app.ws
            .extensions
            .grants
            .insert(format!("0:{name}"), p.grant());
    }
    ready(&mut app, &ctx);
    for p in app.lua.plugins.values() {
        assert!(p.error.is_empty(), "{}", p.error)
    }
    assert!(app.invoke_extension("lua:vault-pulse:show", &ctx));
    assert!(app.invoke_extension("lua:quick-focus:start", &ctx));
    app.lua_frame(&ctx);
    assert_eq!(app.ws.view(), View::Plugin);
    assert_eq!(app.plugin_theme(tokens()).accent, color("#7DCBB7").unwrap());
    let output = ctx.run(Default::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            app.plugin_page(ui, "vault-pulse:pulse");
            app.plugin_slot(ui, Slot::Dashboard);
            app.plugin_slot(ui, Slot::Status);
            app.plugin_slot(ui, Slot::Toolbar);
            app.extensions_view(ui);
        });
    });
    assert!(!output.shapes.is_empty());
    for p in app.lua.plugins.values() {
        assert!(p.error.is_empty(), "{}", p.error)
    }
    app.ws.extensions.safe = true;
    app.lua_frame(&ctx);
    assert_eq!(
        Package::load(&t.0.join(".viro/plugins/quick-focus"), "quick-focus")
            .unwrap()
            .data
            .storage["sessions"],
        1
    );

    assert!(app.plugin_view("vault-pulse:pulse").is_none());
    assert!(!app.has_plugin_slots(&[Slot::Status]));
    assert!(!app.invoke_extension("lua:quick-focus:start", &ctx));
    assert_eq!(app.plugin_theme(tokens()), tokens());
    assert!(app.lua.plugins.values().all(|p| p.vm.is_none()));
}
#[test]
fn hot_reload_unloads_and_requires_new_grants() {
    let t = Temp::new();
    let dir = t.example("quick-focus");
    let mut s = Extensions::default();

    let mut engine = Engine::default();
    let roots = [dir.parent().unwrap().to_owned()];
    fs::write(
        dir.join("main.lua"),
        "function onload(v) api=v end function onunload() api.storage.set('closed',true) end",
    )
    .unwrap();
    s.grants.insert(
        "0:quick-focus".into(),
        Package::load(&dir, "quick-focus").unwrap().grant(),
    );
    engine.discover(&roots, &s, true, &t.snapshot());
    assert!(engine.plugins["quick-focus"].vm.is_none());
    engine.discover(&roots, &s, false, &t.snapshot());
    assert!(engine.plugins["quick-focus"].vm.is_some());
    fs::write(
        dir.join("main.lua"),
        "function onload(v) assert(v.storage.get('closed')) end",
    )
    .unwrap();
    engine.discover(&roots, &s, false, &t.snapshot());
    assert!(engine.plugins["quick-focus"].vm.is_none());
    s.grants.insert(
        "0:quick-focus".into(),
        Package::load(&dir, "quick-focus").unwrap().grant(),
    );
    engine.discover(&roots, &s, false, &t.snapshot());
    assert!(engine.plugins["quick-focus"].vm.is_some());
    let mut m: Json =
        serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
    m["permissions"][0] = json!("vault.read");
    fs::write(dir.join("manifest.json"), m.to_string()).unwrap();
    engine.discover(&roots, &s, false, &t.snapshot());
    assert!(engine.plugins["quick-focus"].vm.is_none());
}
#[test]
fn watcher_triggers_reload_and_command_conflicts_are_visible() {
    let t = Temp::new();
    let dir = t.example("quick-focus");
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    app.ws.extensions.grants.insert(
        "0:quick-focus".into(),
        Package::load(&dir, "quick-focus").unwrap().grant(),
    );
    app.lua_frame(&ctx);
    let old = fs::read_to_string(dir.join("main.lua")).unwrap();
    fs::write(dir.join("main.lua"), old.replace("Ctrl+Alt+J", "Ctrl+K")).unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    while app.lua.dirty.load(Ordering::Acquire) == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10))
    }
    assert_ne!(app.lua.dirty.load(Ordering::Acquire), 0);
    std::thread::sleep(Duration::from_millis(240));
    app.lua_frame(&ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_none());
    app.ws.extensions.grants.insert(
        "0:quick-focus".into(),
        Package::load(&dir, "quick-focus").unwrap().grant(),
    );
    app.lua.initialized = false;
    ready(&mut app, &ctx);
    assert!(app
        .extension_rows(Slot::Command)
        .iter()
        .any(|r| r.id == "lua:quick-focus:start" && r.shortcut.is_empty() && r.conflict.is_some()));
    app.lua.community = true;
    let output = ctx.run(Default::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| app.extensions_view(ui));
    });
    assert!(!output.shapes.is_empty());
    assert!(!app.lua.remote.busy());
}
#[test]
fn registry_and_release_validation() {
    let raw =
        r#"[{"id":"demo","name":"Demo","author":"One","description":"","repo":"owner/repo"}]"#;
    assert_eq!(registry::parse(raw).unwrap().len(), 1);
    for bad in [
        "a/..", "a/../b", "a//b", "repo", "a/b?", "a/%2e", "a/\\b", "a/b..c",
    ] {
        assert!(!registry::repo(bad))
    }
    assert!(registry::parse(&raw.replace("owner/repo", "../repo")).is_err());
    for bad in [
        "http://github.com/a",
        "https://github.com.evil.test",
        "https://user@github.com",
        "https://github.com:444",
    ] {
        assert!(registry::validate(&url::Url::parse(bad).unwrap(), true).is_err())
    }
    assert!(registry::validate(
        &url::Url::parse("https://example.org/registry.json").unwrap(),
        false
    )
    .is_ok());
    assert_eq!(
        registry::newest(r#"{"2.0.0":"1.0.0","1.9.0":"0.1.0","1.10.0":"0.1.0"}"#)
            .unwrap()
            .to_string(),
        "1.10.0"
    );
    assert!(registry::newest(r#"{"1.0.0":"1.0.0"}"#).is_err());
    // Pinned registry entries install exactly their release, if compatible.
    let raw = r#"{"2.0.0":"0.1.0","1.9.0":"0.1.0","3.0.0":"99.0.0"}"#;
    let v = |s| Version::parse(s).unwrap();
    assert_eq!(
        registry::choose(raw, Some(&v("1.9.0"))).unwrap(),
        v("1.9.0")
    );
    assert_eq!(registry::choose(raw, None).unwrap(), v("2.0.0"));
    assert!(registry::choose(raw, Some(&v("3.0.0"))).is_err());
    assert!(registry::choose(raw, Some(&v("1.8.0"))).is_err());
}
fn approve(app: &mut App, dir: &Path, id: &str) {
    app.ws
        .extensions
        .grants
        .insert(format!("0:{id}"), Package::load(dir, id).unwrap().grant());
    app.lua.initialized = false;
}
fn ready(app: &mut App, ctx: &Context) {
    for _ in 0..32 {
        app.lua_frame(ctx);
        if !app.lua.plugins.values().any(|p| p.start) {
            return;
        }
    }
    panic!("startup did not complete")
}
#[test]
fn vault_plugin_code_change_revokes_grant() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    let dir = t.example("quick-focus");
    approve(&mut app, &dir, "quick-focus");
    ready(&mut app, &ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_some());
    fs::write(dir.join("main.lua"), "function onload(v) error('ran') end").unwrap();
    app.lua.initialized = false;
    ready(&mut app, &ctx);
    let p = &app.lua.plugins["quick-focus"];
    assert!(p.vm.is_none() && p.error.is_empty());
    approve(&mut app, &dir, "quick-focus");
    fs::write(dir.join("styles.json"), "{}").unwrap();
    ready(&mut app, &ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_none());
    assert_ne!(digest(["ab", "c", ""]), digest(["a", "bc", ""]));
}
#[test]
fn stale_grant_does_not_enable_new_plugin_with_same_id() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    let dir = t.example("quick-focus");
    approve(&mut app, &dir, "quick-focus");
    fs::rename(&dir, t.0.join("removed")).unwrap();
    let dir = t.example("quick-focus");
    fs::write(dir.join("main.lua"), "function onload(v) end").unwrap();
    ready(&mut app, &ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_none());
    let p = Package::load(&dir, "quick-focus").unwrap();
    let legacy: Grant = serde_json::from_value(json!(p.manifest.permissions)).unwrap();
    assert!(!p.approved(Some(&legacy)));
    let restored = serde_json::from_slice(&serde_json::to_vec(&p.grant()).unwrap()).unwrap();
    assert!(p.approved(Some(&restored)));
}
#[test]
fn pattern_backtracking_is_interrupted() {
    let t = Temp::new();
    let start = Instant::now();
    let e = t
        .run_strict(
            r#"string.find(string.rep("a",20000),string.rep("a*",30).."b")"#,
            &[],
        )
        .err()
        .unwrap();
    assert!(e.to_string().contains("budget"), "{e}");
    assert!(start.elapsed() < Duration::from_millis(150));
}
#[test]
fn sandbox_globals_and_metatables() {
    let t = Temp::new();
    t.run("assert(getfenv==nil and setfenv==nil and load==nil and loadstring==nil and collectgarbage==nil and require==nil and coroutine==nil)",&[]).unwrap();
    assert!(t.run("setmetatable(string,{})", &[]).is_err());
}
#[test]
fn plugin_cannot_navigate_away_from_extensions() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    let dir = t.example("vault-pulse");
    approve(&mut app, &dir, "vault-pulse");
    app.show_view(View::Extensions);
    ready(&mut app, &ctx);
    assert!(app.invoke_extension("lua:vault-pulse:show", &ctx));
    app.lua_frame(&ctx);
    assert_eq!(app.ws.view(), View::Extensions);
    for target in ["extensions", "settings", "other:view", "unknown"] {
        assert!(t
            .run(
                &format!("v.navigation.open_view('{target}')"),
                &["navigation.open"]
            )
            .is_err())
    }
    assert!(t
        .run(
            "v.commands.register({id='foo',label='Bad',key='J',run=function() end})",
            &["ui.command"]
        )
        .is_err());
    let vm = t
        .run(
            "v.navigation.open_view('home') v.navigation.open_note('First.md')",
            &["navigation.open"],
        )
        .unwrap();
    assert_eq!(vm.host.borrow().effects.len(), 1);
}
#[test]
fn attributed_and_bounded_notifications() {
    let t = Temp::new();
    let vm = t
        .run(
            "for _,msg in {'one','one','two','three','four'} do v.ui.notify(msg,true) end",
            &["ui.notify"],
        )
        .unwrap();
    let h = vm.host.borrow();
    assert_eq!(h.effects.len(), 3);
    assert!(matches!(&h.effects[0],Effect::Notify(s) if s=="Vault Pulse: one"));
    for ch in ['\u{1b}', '\u{202e}', '\u{2067}', '\u{200d}'] {
        assert!(t
            .run(&format!("v.ui.notify('bad{ch}')"), &["ui.notify"])
            .is_err());
        assert!(Manifest::parse(
            &RAW.replace("Vault Pulse", &format!("Vault{ch}Pulse")),
            None
        )
        .is_err())
    }
}
#[test]
fn theme_contrast_and_recovery_views() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    let dir = t.example("quick-focus");
    let p = Package::load(&dir, "quick-focus").unwrap();
    for raw in [
        r##"{"text":"#111111","panel":"#111111"}"##,
        r##"{"error":"#000000","bg":"#111111"}"##,
    ] {
        assert!(styles(raw, &p.manifest)
            .unwrap_err()
            .to_string()
            .contains("contrast"))
    }
    approve(&mut app, &dir, "quick-focus");
    ready(&mut app, &ctx);
    assert_ne!(app.plugin_theme(tokens()), tokens());
    for view in [View::Extensions, View::Settings] {
        app.show_view(view);
        assert_eq!(app.plugin_theme(tokens()), tokens())
    }
    app.execute(commands::Action::DisablePlugins, &ctx);
    assert!(app.lua_safe() && app.lua.plugins.is_empty())
}
#[test]
fn install_rejects_hash_mismatch() {
    use sha2::{Digest, Sha256};
    let hash = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
    let pins = Some(BTreeMap::from([
        ("manifest.json".into(), hash(RAW)),
        ("main.lua".into(), hash("script")),
    ]));
    assert!(registry::verify(&pins, RAW, "script", None).is_ok());
    assert!(registry::verify(&pins, RAW, "modified", None).is_err());
    assert!(registry::verify(&pins, "modified", "script", None).is_err());
}
#[test]
fn private_addresses_and_redirects_rejected() {
    use url::Url;
    for url in [
        "https://127.0.0.1",
        "https://[::1]",
        "https://[::ffff:127.0.0.1]",
        "https://[fc00::2]",
        "https://[fe80::1]",
        "https://0.0.0.0",
        "https://10.0.0.1",
        "https://169.254.169.254",
        "https://localhost.",
        "https://localhost",
        "https://foo.local",
        "http://example.org",
        "https://user@example.org",
    ] {
        assert!(
            registry::validate(&Url::parse(url).unwrap(), false).is_err(),
            "{url}"
        );
    }
    assert!(network::redirect(
        &Url::parse("https://example.org").unwrap(),
        &Url::parse("https://example.net").unwrap(),
        false
    )
    .is_err());
}
#[test]
fn windows_names_and_alternate_streams() {
    let t = Temp::new();
    for entry in ["CON.lua", "nul.lua", "Lpt9.lua", "aux.lua", "COM1.lua"] {
        let mut m: Json = serde_json::from_str(RAW).unwrap();
        m["entry"] = json!(entry);
        assert!(Manifest::parse(&m.to_string(), None).is_err());
    }
    assert!(!id("lpt9"));
    for path in ["First.md:secret", r"\\?\C:\First.md"] {
        assert!(t
            .run(&format!("v.vault.read_note([[{path}]])"), &["vault.read"])
            .is_err())
    }
}
#[test]
fn hostile_callback_and_recursive_storage_return_errors() {
    let t = Temp::new();
    let vm=t.run("v.commands.register({id='bad',label='Bad',run=function() v.storage.all() local t={} t.a=t v.storage.set('bad',t) end})",&["ui.command","storage.private"]).unwrap();
    let f = vm.host.borrow().commands["bad"].run.clone();
    assert!(vm.call::<()>(f, ()).is_err());
}
#[test]
fn rapid_storage_changes_write_once() {
    let t = Temp::new();
    let vm = t
        .run(
            "for i=1,100 do v.storage.set('value',i) end",
            &["storage.private"],
        )
        .unwrap();
    let mut h = vm.host.borrow_mut();
    h.flush(Some(&Context::default())).unwrap();
    assert_eq!(h.pending.writes, 0);
    h.pending.dirty_since = Some(Instant::now() - Duration::from_secs(1));
    h.flush(Some(&Context::default())).unwrap();
    h.flush(None).unwrap();
    assert_eq!(h.pending.writes, 1);
    assert_eq!(
        Package::load(&h.package.dir, "vault-pulse")
            .unwrap()
            .data
            .storage["value"],
        100
    );
}
#[test]
fn large_registry_skips_bad_entries() {
    let mut rows=(0..5000).map(|i|json!({"id":format!("demo-{i}"),"name":"Demo","description":"","author":"Author","repo":"one/two"})).collect::<Vec<_>>();
    rows.extend([json!(false), json!({"bad":true}), rows[0].clone()]);
    let raw = serde_json::to_vec(&rows).unwrap();
    let start = Instant::now();
    let (list, _) = catalog::parse(&raw[..]).unwrap();
    assert_eq!((list.entries.len(), list.skipped), (5000, 3));
    assert!(start.elapsed() < Duration::from_secs(3));
}
#[test]
fn registry_etag_cache_round_trip() {
    let t = Temp::new();
    let path = t.0.join("registry.cache");
    catalog::save(&path, "W/\"test\"", b"[]").unwrap();
    assert_eq!(
        catalog::load(&path).unwrap(),
        ("W/\"test\"".into(), "[]".into())
    );
    assert!(catalog::save(&path, "bad\nheader", b"[]").is_err());
}
#[test]
fn idle_frames_cache_widgets_and_selection_invalidates() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    let dir = t.example("quick-focus");
    fs::write(
        dir.join("main.lua"),
        r#"
 function onload(v)
 local renders=0
 v.ui.register_slot("status",function()
 renders+=1
 return {type="text",text=tostring(renders)}
 end)
 v.commands.register({id="count",label="Count",run=function() return renders end})
 end"#,
    )
    .unwrap();
    approve(&mut app, &dir, "quick-focus");
    ready(&mut app, &ctx);
    let draw = |app: &mut App| {
        ctx.run(Default::default(), |ctx| {
            app.lua_frame(ctx);
            CentralPanel::default().show(ctx, |ui| app.plugin_slot(ui, Slot::Status));
        })
    };
    let count = |app: &App| {
        let vm = app.lua.plugins["quick-focus"].vm.as_ref().unwrap();
        let f = vm.host.borrow().commands["count"].run.clone();
        vm.call::<usize>(f, ()).unwrap()
    };
    for _ in 0..100 {
        let _ = draw(&mut app);
    }
    assert_eq!(count(&app), 1);
    let out = draw(&mut app);
    assert_eq!(
        out.viewport_output[&ViewportId::ROOT].repaint_delay,
        Duration::MAX
    );
    app.selected = Some(0);
    let _ = draw(&mut app);
    assert_eq!(count(&app), 2);
}
#[test]
fn eight_runaway_renderers_share_frame_budget_and_are_quarantined() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    for i in 0..8 {
        let id = format!("loop-{i}");
        let dir = t.0.join(".viro/plugins").join(&id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("manifest.json"), RAW.replace("vault-pulse", &id)).unwrap();
        fs::write(
            dir.join("main.lua"),
            "function onload(v) v.ui.register_slot('status',function() while true do end end) end",
        )
        .unwrap();
        approve(&mut app, &dir, &id);
    }
    ready(&mut app, &ctx);
    assert_eq!(
        app.lua.plugins.values().filter(|p| p.vm.is_some()).count(),
        8
    );
    let mut frames = 0;
    for _ in 0..40 {
        let start = Instant::now();
        let _ = ctx.run(Default::default(), |ctx| {
            app.lua_frame(ctx);
            CentralPanel::default().show(ctx, |ui| app.plugin_slot(ui, Slot::Status));
        });
        assert!(start.elapsed() < Duration::from_millis(100));
        frames += 1;
        if app.lua.plugins.values().all(|p| p.vm.is_none()) {
            break;
        }
    }
    assert!(frames >= 20);
    for p in app.lua.plugins.values() {
        assert_eq!(p.error, "Disabled: exceeded CPU budget")
    }
}
#[test]
fn safe_mode_and_failed_load_never_call_unload() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    let dir = t.example("quick-focus");
    let script = "function onload(v) api=v end function onunload() api.storage.set('ran',true) end";
    fs::write(dir.join("main.lua"), script).unwrap();
    approve(&mut app, &dir, "quick-focus");
    ready(&mut app, &ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_some());
    app.ws.extensions.safe = true;
    app.lua_frame(&ctx);
    assert!(!dir.join("data.json").exists());
    let mut package = Package::load(&dir, "quick-focus").unwrap();
    package.script = script.replace("api=v", "api=v error('failed')");
    assert!(Vm::new(package, t.snapshot()).is_err());
    assert!(!dir.join("data.json").exists());
}
#[test]
fn memoized_graph_tables_are_read_only() {
    let t = Temp::new();
    t.run("assert(rawequal(v.vault.list_notes(),v.vault.list_notes())) assert(rawequal(v.graph.tags(),v.graph.tags())) assert(rawequal(v.graph.orphans(),v.graph.orphans()))",&["vault.read","graph.read"]).unwrap();
    assert!(t.run("v.graph.tags()[1]='bad'", &["graph.read"]).is_err());
}
#[test]
fn vault_collision_warns_and_cannot_inherit_global_grant() {
    let vault = Temp::new();
    let global = Temp::new();
    let a = vault.example("quick-focus");
    let b = global.example("quick-focus");
    let roots = [
        a.parent().unwrap().to_owned(),
        b.parent().unwrap().to_owned(),
    ];
    let mut settings = Extensions::default();
    settings.grants.insert(
        "1:quick-focus".into(),
        Package::load(&b, "quick-focus").unwrap().grant(),
    );
    let mut engine = Engine::default();
    engine.discover(&roots, &settings, false, &vault.snapshot());
    assert_eq!(
        engine.errors,
        ["Space plugin quick-focus shadows global plugin"]
    );
    let p = &engine.plugins["quick-focus"];
    assert!(p.shadow && p.vm.is_none());
    fs::rename(a, vault.0.join("retired")).unwrap();
    engine.discover(&roots, &settings, false, &vault.snapshot());
    assert!(engine.plugins["quick-focus"].vm.is_some());
}
#[test]
fn discovery_never_mutates_and_installer_prunes_only_validated_backups() {
    let t = Temp::new();
    let root = t.0.join("plugins");
    fs::create_dir(&root).unwrap();
    let unowned = [
        ".install-42",
        ".install-personal",
        ".backup-demo-1",
        ".backup-demo-20",
        ".backup-demo-3",
        ".backup-other-1",
    ];
    for name in unowned {
        fs::create_dir(root.join(name)).unwrap()
    }
    let settings = Extensions::default();
    let mut engine = Engine::default();
    // Safe Mode and normal discovery are strictly non-mutating.
    engine.discover(std::slice::from_ref(&root), &settings, true, &t.snapshot());
    engine.discover(std::slice::from_ref(&root), &settings, false, &t.snapshot());
    for name in unowned {
        assert!(
            root.join(name).exists(),
            "{name} should not be pruned by discovery"
        );
    }

    // Only validated completed backups recorded under the installer lease are pruned past 2.
    let lease = registry::InstallerLease::take(&root).unwrap();
    registry::retain_backups(&lease).unwrap();
    for name in unowned {
        assert!(
            root.join(name).exists(),
            "{name} is unowned and must remain"
        );
    }
}

#[test]
fn revoking_plugin_suppresses_onunload_and_forgets_inactive_grants() {
    let t = Temp::new();
    let dir = t.example("quick-focus");
    fs::write(
        dir.join("main.lua"),
        "function onload(v) api=v end function onunload() api.storage.set('revoked_unload',true) end",
    )
    .unwrap();
    let mut settings = Extensions::default();
    settings.grants.insert(
        "0:quick-focus".into(),
        Package::load(&dir, "quick-focus").unwrap().grant(),
    );
    let mut engine = Engine::default();
    let roots = [dir.parent().unwrap().to_owned()];
    engine.discover(&roots, &settings, false, &t.snapshot());
    assert!(engine.plugins["quick-focus"].vm.is_some());

    // Revoking stops the VM and suppresses onunload.
    assert!(engine.revoke_plugin("quick-focus", &mut settings));
    assert!(!settings.grants.contains_key("0:quick-focus"));
    assert!(engine.plugins["quick-focus"].vm.is_none());
    assert!(!Package::load(&dir, "quick-focus")
        .unwrap()
        .data
        .storage
        .contains_key("revoked_unload"));

    // Forgetting a stored grant works even when the plugin is inactive (e.g. Safe Mode or code changed).
    settings.grants.insert(
        "0:quick-focus".into(),
        Package::load(&dir, "quick-focus").unwrap().grant(),
    );
    engine.discover(&roots, &settings, true, &t.snapshot());
    assert!(engine.plugins["quick-focus"].vm.is_none());
    assert!(engine.revoke_plugin("quick-focus", &mut settings));
    assert!(!settings.grants.contains_key("0:quick-focus"));
}

#[test]
fn pinned_plugins_reject_unpinned_assets_and_silent_downgrades() {
    use sha2::{Digest, Sha256};
    let hash = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
    let pins = Some(BTreeMap::from([
        ("manifest.json".into(), hash(RAW)),
        ("main.lua".into(), hash("script")),
    ]));
    // Unpinned styles.json fetched alongside pinned manifest/script must be rejected.
    assert!(registry::verify(&pins, RAW, "script", Some("{}")).is_err());

    let mut installed = registry::Entry {
        id: "vault-pulse".into(),
        name: "Vault Pulse".into(),
        author: "test".into(),
        description: String::new(),
        repo: "owner/repo".into(),
        branch: Some("main".into()),
        sha256: pins.clone(),
        version: Some(Version::parse("1.0.0").unwrap()),
        digest: String::new(),
        haystack: String::new(),
    };
    assert!(installed.valid());
    let mut missing_version = installed.clone();
    missing_version.version = None;
    assert!(!missing_version.valid());

    // Refreshed entry that drops pins or changes branch must be rejected.
    let mut dropped_pins = installed.clone();
    dropped_pins.sha256 = None;
    dropped_pins.version = Some(Version::parse("2.0.0").unwrap());
    assert!(registry::check_candidate(&installed, Some(&dropped_pins)).is_err());
    assert!(registry::plan_install(
        &installed,
        Some((&installed, &Version::parse("1.0.0").unwrap(), "base-digest")),
        Some(&dropped_pins),
        PathBuf::from("plugins"),
    )
    .is_err());

    let mut changed_branch = installed.clone();
    changed_branch.branch = Some("evil".into());
    assert!(registry::check_candidate(&installed, Some(&changed_branch)).is_err());

    // A properly pinned upgrade on the same origin and branch succeeds.
    installed.version = Some(Version::parse("1.0.0").unwrap());
    let mut pinned_upgrade = installed.clone();
    pinned_upgrade.version = Some(Version::parse("2.0.0").unwrap());
    let plan = registry::plan_install(
        &installed,
        Some((&installed, &Version::parse("1.0.0").unwrap(), "base-digest")),
        Some(&pinned_upgrade),
        PathBuf::from("plugins"),
    )
    .unwrap();
    assert!(plan.require_pins);
    assert_eq!(plan.pinned_version, Some(Version::parse("2.0.0").unwrap()));
    assert_eq!(plan.expected_base_digest.as_deref(), Some("base-digest"));
}
#[test]
fn watcher_ignores_storage_noise_and_hidden_staging() {
    use notify::{
        event::{CreateKind, ModifyKind},
        Event, EventKind,
    };
    let roots = [PathBuf::from("plugins")];
    let change =
        |path: &str, kind| watch_event(&roots, &Event::new(kind).add_path(roots[0].join(path)));
    let modify = EventKind::Modify(ModifyKind::Any);
    for path in [
        "demo/data.json",
        "demo/data.123.tmp",
        "demo",
        ".install-1/main.lua",
        ".backup-demo-2/manifest.json",
        "demo/sub/main.lua",
    ] {
        assert!(!change(path, modify), "{path}")
    }
    for path in [
        "demo/main.lua",
        "demo/styles.json",
        "demo/source.json",
        "demo/manifest.json",
    ] {
        assert!(change(path, modify), "{path}")
    }
    assert!(change("demo", EventKind::Create(CreateKind::Folder)))
}
#[test]
fn registry_worker_cancels_without_search_slots() {
    let job = network::NetJob::new(|cancel| {
        let until = Instant::now() + Duration::from_secs(2);
        while !cancel.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::yield_now()
        }
        (
            cancel.load(Ordering::Acquire),
            std::thread::current()
                .name()
                .unwrap_or_default()
                .to_string(),
        )
    })
    .unwrap();
    job.cancel.store(true, Ordering::Release);
    let ctx = Context::default();
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(result) = job.poll(&ctx) {
            assert_eq!(result, (true, "viro-registry".into()));
            break;
        }
        assert!(Instant::now() < until);
        std::thread::yield_now()
    }
}
#[test]
fn legacy_registry_placeholder_is_retired() {
    let s:Extensions=serde_json::from_value(json!({"registry":"https://raw.githubusercontent.com/viro-app/viro-releases/main/community-plugins.json","grants":{"0:demo":["ui.notify"]}})).unwrap();
    assert_eq!(s.registry, "");
    assert!(s.grants["0:demo"].digest.is_empty());
}

#[test]
fn host_callbacks_enforce_shared_frame_deadline_and_call_budget() {
    let t = Temp::new();
    let vm = t
        .run(
            r#"
            v.commands.register({
                id = "work",
                label = "Work",
                run = function()
                    v.vault.stats()
                    v.vault.list_notes()
                    v.graph.tags()
                end
            })
            v.commands.register({
                id = "tick",
                label = "Tick",
                run = function()
                    v.vault.stats()
                end
            })
            "#,
            &["ui.command", "vault.read", "graph.read"],
        )
        .unwrap();
    let work = vm.host.borrow().commands["work"].run.clone();
    let tick_fn = vm.host.borrow().commands["tick"].run.clone();

    // An already-expired frame deadline stops host callbacks immediately.
    vm.begin_frame(Instant::now() - Duration::from_millis(1));
    let err = vm.call::<()>(work, ()).unwrap_err();
    assert!(err.to_string().contains("budget"), "{err}");
    assert!(vm.overrun.get());

    // Multiple calls within one frame share one host call budget.
    vm.begin_frame(Instant::now() + Duration::from_secs(5));
    for _ in 0..256 {
        vm.call::<()>(tick_fn.clone(), ()).unwrap();
    }
    assert!(vm.exhausted());
    let err = vm.call::<()>(tick_fn, ()).unwrap_err();
    assert!(err.to_string().contains("host call limit"), "{err}");
}

#[test]
fn pending_state_stays_dirty_until_ack_and_retries_after_failure() {
    let t = Temp::new();
    let dir = t.example("vault-pulse");
    let mut pkg = Package::load(&dir, "vault-pulse").unwrap();
    let mut pending = Pending::default();

    // Block data.json with a directory so the atomic replace fails immediately.
    fs::create_dir(dir.join("data.json")).unwrap();
    pkg.data.storage.insert("count".into(), json!(7));
    pending.mark_storage("count".into(), json!(7));
    assert!(pending.is_dirty());
    assert_eq!(pending.latest_revision(), 1);
    assert_eq!(pending.persisted_revision(), 0);

    let err = pending.flush(&mut pkg, None).unwrap_err();
    assert!(!err.to_string().is_empty());
    // Failure must keep dirty state and schedule backoff instead of dropping writes.
    assert!(pending.is_dirty());
    assert_eq!(pending.persisted_revision(), 0);
    assert!(pending.retry_after().is_some());

    // Remove the obstruction and verify sync flush commits and clears dirty state.
    fs::remove_dir(dir.join("data.json")).unwrap();
    pending.flush(&mut pkg, None).unwrap();
    assert!(!pending.is_dirty());
    assert_eq!(pending.persisted_revision(), pending.latest_revision());
    assert_eq!(
        Package::load(&dir, "vault-pulse").unwrap().data.storage["count"],
        json!(7)
    );

    // Sending to the background writer must keep dirty=true until ack is received.
    let ctx = Context::default();
    pkg.data.storage.insert("count".into(), json!(8));
    pending.mark_storage("count".into(), json!(8));
    pending.dirty_since = Some(Instant::now() - Duration::from_secs(1));
    pending.flush(&mut pkg, Some(&ctx)).unwrap();
    assert!(pending.is_dirty());
    assert_eq!(pending.persisted_revision(), 1);
    pending.flush(&mut pkg, None).unwrap();
    assert!(!pending.is_dirty());
    assert_eq!(pending.persisted_revision(), 2);
}

#[test]
fn concurrent_windows_merge_plugin_state_under_os_lock() {
    let t = Temp::new();
    let dir = t.example("vault-pulse");
    let mut win_a = Package::load(&dir, "vault-pulse").unwrap();
    let mut win_b = Package::load(&dir, "vault-pulse").unwrap();
    let mut pending_a = Pending::default();
    let mut pending_b = Pending::default();

    win_a.data.storage.insert("from_a".into(), json!("alpha"));
    win_a.data.settings.insert("max_items".into(), json!(25));
    pending_a.mark_storage("from_a".into(), json!("alpha"));
    pending_a.mark_setting("max_items".into(), json!(25));
    pending_a.flush(&mut win_a, None).unwrap();
    assert_eq!(win_a.data.revision, 1);

    // Window B started from revision 0 and writes a disjoint key; neither write is lost.
    win_b.data.storage.insert("from_b".into(), json!("beta"));
    pending_b.mark_storage("from_b".into(), json!("beta"));
    pending_b.flush(&mut win_b, None).unwrap();
    assert_eq!(win_b.data.revision, 2);
    assert_eq!(win_b.data.storage["from_a"], json!("alpha"));
    assert_eq!(win_b.data.storage["from_b"], json!("beta"));

    let on_disk = Package::load(&dir, "vault-pulse").unwrap().data;
    assert_eq!(on_disk.revision, 2);
    assert_eq!(on_disk.storage["from_a"], json!("alpha"));
    assert_eq!(on_disk.storage["from_b"], json!("beta"));
    assert_eq!(on_disk.settings["max_items"], json!(25));
    // Lock file must live outside the plugin install folder.
    let entries: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(!entries.iter().any(|n| n.ends_with(".lock")), "{entries:?}");
}

#[test]
fn read_only_window_disables_durable_grants_and_allows_session_stop_only() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    assert!(!app.can_persist_grants());
    let dir = t.example("quick-focus");
    approve(&mut app, &dir, "quick-focus");
    ready(&mut app, &ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_some());

    let output = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 800.))),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| app.plugins_ui(ui));
        },
    );
    assert!(output.shapes.iter().any(|s| {
        matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("Read-only window"))
    }));
    assert!(output
        .shapes
        .iter()
        .any(|s| { matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Stop for session") }));

    // Session stop halts the plugin in this window without mutating stored grants.
    assert!(app.lua.stop_for_session("quick-focus"));
    assert!(app.lua.plugins["quick-focus"].vm.is_none());
    assert!(app.ws.extensions.grants.contains_key("0:quick-focus"));
    app.lua.initialized = false;
    ready(&mut app, &ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_none());

    // A writable window has durable grant persistence enabled and no read-only banner.
    let (lock, _) = cache::acquire(t.0.join("session.json")).unwrap();
    app.writer = Some(lock);
    assert!(app.can_persist_grants());
    let writable_output = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 800.))),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| app.plugins_ui(ui));
        },
    );
    assert!(!writable_output.shapes.iter().any(|s| {
        matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("Read-only window"))
    }));
}

#[test]
fn watcher_rehashes_same_size_same_mtime_edits_and_overflow_rescans() {
    use notify::{
        event::{Flag, ModifyKind},
        Event, EventKind,
    };
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    let dir = t.example("quick-focus");
    let script_path = dir.join("main.lua");
    let orig = "function onload(v) local tag='AAAA' end";
    let same_len_1 = "function onload(v) local tag='BBBB' end";
    let same_len_2 = "function onload(v) local tag='CCCC' end";
    assert_eq!(orig.len(), same_len_1.len());
    assert_eq!(orig.len(), same_len_2.len());
    fs::write(&script_path, orig).unwrap();
    let orig_mtime = fs::metadata(&script_path).unwrap().modified().unwrap();

    approve(&mut app, &dir, "quick-focus");
    ready(&mut app, &ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_some());
    let orig_digest = app.lua.plugins["quick-focus"].package.digest.clone();

    // Edit to the exact same byte length and restore the exact same mtime.
    fs::write(&script_path, same_len_1).unwrap();
    fs::File::options()
        .write(true)
        .open(&script_path)
        .unwrap()
        .set_modified(orig_mtime)
        .unwrap();
    assert_eq!(
        app.lua.plugins["quick-focus"].stamp,
        metadata(&dir, "main.lua")
    );

    let roots = app.lua.roots.clone();
    let ev = Event::new(EventKind::Modify(ModifyKind::Data(
        notify::event::DataChange::Content,
    )))
    .add_path(script_path.clone());
    assert!(record_watch_event(
        &roots,
        &app.lua.watch_state,
        &app.lua.dirty,
        Ok(ev)
    ));
    app.lua.scan(&roots, &app.ws.extensions, false);
    let p = &app.lua.plugins["quick-focus"];
    assert!(p.vm.is_none());
    assert_ne!(p.package.digest, orig_digest);
    assert_eq!(p.package.script, same_len_1);

    // Re-approve, edit again with same size + mtime, and trigger a watcher overflow rescan.
    approve(&mut app, &dir, "quick-focus");
    ready(&mut app, &ctx);
    assert!(app.lua.plugins["quick-focus"].vm.is_some());
    fs::write(&script_path, same_len_2).unwrap();
    fs::File::options()
        .write(true)
        .open(&script_path)
        .unwrap()
        .set_modified(orig_mtime)
        .unwrap();
    let overflow = Event::new(EventKind::Any).set_flag(Flag::Rescan);
    assert!(record_watch_event(
        &roots,
        &app.lua.watch_state,
        &app.lua.dirty,
        Ok(overflow)
    ));
    app.lua.scan(&roots, &app.ws.extensions, false);
    let p = &app.lua.plugins["quick-focus"];
    assert!(p.vm.is_none());
    assert_eq!(p.package.script, same_len_2);
}

#[test]
fn registry_url_draft_is_transient_and_query_urls_stay_session_only() {
    let t = Temp::new();
    let ctx = Context::default();
    let mut app = App::new(t.0.clone(), &ctx);
    let (lock, _) = cache::acquire(t.0.join("session.json")).unwrap();
    app.writer = Some(lock);

    // Typing into the draft must never mutate the persisted workspace registry URL.
    *app.registry_draft_mut() = "https://example.org/partial".into();
    assert_eq!(app.ws.extensions.registry, "");

    // Invalid, non-HTTPS, credentialed, or private URLs are rejected and not saved.
    for bad in [
        "http://example.org/registry.json",
        "https://user:pass@example.org/registry.json",
        "https://127.0.0.1/registry.json",
        "https://localhost/registry.json",
        "not a url",
    ] {
        *app.registry_draft_mut() = bad.into();
        assert!(app.confirm_registry_draft(true).is_none(), "{bad}");
        assert_eq!(app.ws.extensions.registry, "", "{bad}");
    }

    // Signed/query URLs may be fetched for this session only and are never saved.
    let signed = "https://example.org/community-plugins.json?sig=secret-token";
    *app.registry_draft_mut() = signed.into();
    assert_eq!(app.confirm_registry_draft(true).as_deref(), Some(signed));
    assert_eq!(app.ws.extensions.registry, "");

    // Valid public credential-free HTTPS URLs without query/fragment persist on confirm.
    let clean = "https://example.org/community-plugins.json";
    *app.registry_draft_mut() = clean.into();
    assert_eq!(app.confirm_registry_draft(true).as_deref(), Some(clean));
    assert_eq!(app.ws.extensions.registry, clean);

    // In a read-only window, confirming uses the URL for this session without saving.
    app.writer = None;
    let other = "https://example.net/plugins.json";
    *app.registry_draft_mut() = other.into();
    assert_eq!(app.confirm_registry_draft(true).as_deref(), Some(other));
    assert_eq!(app.ws.extensions.registry, clean);
}
