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
    fn run(&self, script: &str, permissions: &[&str]) -> mlua::Result<Vm> {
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
    let e = t.run("while true do end", &[]).err().unwrap();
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
        .run(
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
fn discovery_prunes_only_owned_staging_and_old_backups() {
    let t = Temp::new();
    let root = t.0.join("plugins");
    fs::create_dir(&root).unwrap();
    for name in [
        ".install-42",
        ".install-personal",
        ".backup-demo-1",
        ".backup-demo-20",
        ".backup-demo-3",
        ".backup-other-1",
    ] {
        fs::create_dir(root.join(name)).unwrap()
    }
    let until = Instant::now() + Duration::from_secs(2);
    while root.join(".install-42").exists() && Instant::now() < until {
        registry::cleanup(&root);
        std::thread::yield_now()
    }
    assert!(!root.join(".install-42").exists() && !root.join(".backup-demo-1").exists());
    for name in [
        ".install-personal",
        ".backup-demo-20",
        ".backup-demo-3",
        ".backup-other-1",
    ] {
        assert!(root.join(name).exists())
    }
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
