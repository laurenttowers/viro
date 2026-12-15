use super::*;
use mlua::{Error as E, LuaSerdeExt, Value, VmState};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Event {
    Graph,
    View,
    Note,
    Search,
}
pub(super) enum Effect {
    Note(String),
    View(String),
    Notify(String),
}
pub(super) struct Command {
    pub label: String,
    pub key: Option<String>,
    pub run: Function,
}
#[derive(Clone)]
pub(super) struct Snapshot {
    pub graph: Arc<Graph>,
    pub root: PathBuf,
    pub active: Option<usize>,
}
const HOST_CALL_LIMIT: u32 = 256;
const CALL_BUDGET: Duration = Duration::from_millis(15);

#[cfg(not(test))]
fn call_budget() -> Duration {
    CALL_BUDGET
}
// Tests that only check plugin behaviour run on busy CI runners in debug builds, where 15 ms
// of wall-clock time is not enough. They raise the budget for one call; budget tests keep it.
#[cfg(test)]
thread_local! {
    pub(super) static TEST_CALL_BUDGET: Cell<Duration> = const { Cell::new(CALL_BUDGET) };
}
#[cfg(test)]
fn call_budget() -> Duration {
    TEST_CALL_BUDGET.with(Cell::get)
}

fn check_deadline(deadline: &Cell<Instant>) -> mlua::Result<()> {
    if Instant::now() >= deadline.get() {
        return Err(E::runtime("execution budget exceeded"));
    }
    Ok(())
}

fn build_bounded_sequence<'a>(
    l: &Lua,
    deadline: &Cell<Instant>,
    iter: impl IntoIterator<Item = &'a str>,
) -> mlua::Result<Table> {
    let table = l.create_table()?;
    for (idx, item) in iter.into_iter().enumerate() {
        if idx & 63 == 0 {
            check_deadline(deadline)?;
        }
        table.raw_set(idx + 1, item)?;
    }
    check_deadline(deadline)?;
    Ok(table)
}

pub(super) struct Host {
    pub snapshot: Snapshot,
    pub package: Package,
    pub effects: Vec<Effect>,
    pub commands: BTreeMap<String, Command>,
    pub views: BTreeMap<String, (String, Function)>,
    pub slots: BTreeMap<String, Function>,
    pub events: [Option<Function>; 4],
    memo: [Option<mlua::RegistryKey>; 3],
    last_nav: Option<Instant>,
    notices: std::collections::VecDeque<Instant>,
    previous: String,
    bytes: usize,
    loading: bool,
    pub revoked: bool,
    pub pending: Pending,
    calls: u32,
    deadline: Rc<Cell<Instant>>,
}
impl Host {
    pub fn flush(&mut self, ctx: Option<&Context>) -> Result<()> {
        self.pending.flush(&mut self.package, ctx)
    }
    pub fn navigate(&mut self, e: Effect) {
        if self
            .last_nav
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
        {
            self.last_nav = Some(Instant::now());
            self.effects.push(e)
        }
    }
    fn check_deadline(&self) -> mlua::Result<()> {
        check_deadline(&self.deadline)
    }
    fn memoize(
        &mut self,
        l: &Lua,
        index: usize,
        build: impl FnOnce(&Graph, &Cell<Instant>) -> mlua::Result<Table>,
    ) -> mlua::Result<Table> {
        if let Some(key) = &self.memo[index] {
            return l.registry_value(key);
        }
        let table = build(&self.snapshot.graph, &self.deadline)?;
        table.set_readonly(true);
        self.memo[index] = Some(l.create_registry_value(table.clone())?);
        Ok(table)
    }
    pub fn set_setting(&mut self, key: &str, value: Json) -> Result<()> {
        self.bytes = updated_size(self.bytes, &self.package.data.settings, key, &value)?;
        self.package.data.settings.insert(key.into(), value.clone());
        self.pending.mark_setting(key.into(), value);
        Ok(())
    }
    fn register(&self, k: &str, used: bool) -> mlua::Result<()> {
        if !self.loading
            || !key(k)
            || used
            || self.commands.len()
                + self.views.len()
                + self.slots.len()
                + self.events.iter().flatten().count()
                >= 64
        {
            return Err(E::runtime("invalid, duplicate or late registration"));
        }
        Ok(())
    }
    fn setting(&self, k: &str) -> Option<&Json> {
        let s = self.package.manifest.settings.iter().find(|s| s.id == k)?;
        Some(
            self.package
                .data
                .settings
                .get(k)
                .filter(|v| s.accepts(v))
                .unwrap_or(&s.default),
        )
    }
    fn check(&mut self, p: &str) -> mlua::Result<()> {
        if self.revoked {
            return Err(E::runtime("permission revoked"));
        }
        self.check_deadline()?;
        self.calls += 1;
        if self.calls > HOST_CALL_LIMIT || self.effects.len() >= 32 {
            return Err(E::runtime("host call limit"));
        }
        if !p.is_empty() && !self.package.manifest.allows(p) {
            return Err(E::runtime(format!("permission denied: {p}")));
        }
        Ok(())
    }
}
fn updated_size(
    bytes: usize,
    map: &BTreeMap<String, Json>,
    key: &str,
    value: &Json,
) -> Result<usize> {
    let size = serde_json::to_vec(value)?.len();
    let total = if let Some(old) = map.get(key) {
        bytes.saturating_sub(serde_json::to_vec(old)?.len()) + size
    } else {
        bytes + key.len() + 3 + usize::from(!map.is_empty()) + size
    };
    if total > DATA as usize {
        return Err("storage limit".into());
    }
    Ok(total)
}
fn bounded(s: String) -> mlua::Result<String> {
    if !clean_display(&s) {
        return Err(E::runtime("unsafe display string"));
    }
    if s.len() > 2048 {
        return Err(E::runtime("string too long"));
    }
    Ok(s)
}
// Walk raw tables with a shared budget. Aliases and cycles count on every visit.
fn json(v: Value, depth: usize, left: &mut usize, deadline: &Cell<Instant>) -> mlua::Result<Json> {
    let fail = || E::runtime("invalid or oversized storage value");
    check_deadline(deadline)?;
    *left = left.checked_sub(8).ok_or_else(fail)?;
    if depth > 16 {
        return Err(fail());
    }
    Ok(match v {
        Value::Nil => Json::Null,
        Value::Boolean(b) => b.into(),
        Value::Integer(i) => i.into(),
        Value::Number(n) if n.is_finite() => n.into(),
        Value::String(s) => {
            *left = left.checked_sub(s.as_bytes().len()).ok_or_else(fail)?;
            s.to_str()?.to_string().into()
        }
        Value::Table(t) => {
            let mut values = serde_json::Map::new();
            let mut seq = Vec::new();
            for (idx, pair) in t.pairs::<Value, Value>().enumerate() {
                if idx & 31 == 0 {
                    check_deadline(deadline)?;
                }
                let (k, v) = pair?;
                let val = json(v, depth + 1, left, deadline)?;
                match k {
                    Value::String(k) if seq.is_empty() => {
                        *left = left.checked_sub(k.as_bytes().len()).ok_or_else(fail)?;
                        values.insert(k.to_str()?.to_string(), val);
                    }
                    Value::Integer(i) if values.is_empty() && i as usize == seq.len() + 1 => {
                        seq.push(val)
                    }
                    _ => return Err(fail()),
                }
            }
            if seq.is_empty() {
                Json::Object(values)
            } else {
                Json::Array(seq)
            }
        }
        _ => return Err(fail()),
    })
}
fn note_path(s: &Snapshot, path: &str) -> Result<PathBuf> {
    if path.contains([':', '\\'])
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        || !s
            .graph
            .path_id(path)
            .is_some_and(|i| i < s.graph.notes && s.graph.nodes[i].path == path)
    {
        return Err("expected indexed note path".into());
    }
    let root = s.root.canonicalize()?;
    let file = root.join(path).canonicalize()?;
    if !file.starts_with(root)
        || !file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return Err("outside space".into());
    }
    Ok(file)
}
fn read_note(snapshot: &Snapshot, path: &str, deadline: &Cell<Instant>) -> Result<String> {
    if Instant::now() >= deadline.get() {
        return Err("execution budget exceeded".into());
    }
    let file = note_path(snapshot, path)?;
    #[cfg(not(windows))]
    {
        if Instant::now() >= deadline.get() {
            return Err("execution budget exceeded".into());
        }
        read(&file, SCRIPT)
    }
    #[cfg(windows)]
    {
        use std::{
            io::Read,
            os::windows::{
                ffi::OsStringExt,
                fs::{MetadataExt, OpenOptionsExt},
                io::AsRawHandle,
            },
        };
        use windows_sys::Win32::Storage::FileSystem::{
            GetFinalPathNameByHandleW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        let f = fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(snapshot.root.join(path))?;
        let meta = f.metadata()?;
        if !meta.is_file()
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || meta.len() > SCRIPT
        {
            return Err("unsafe note file".into());
        }
        let mut buf = vec![0u16; 32768];
        // SAFETY: f owns the live handle and buf holds the supplied number of UTF-16 units.
        let n = unsafe {
            GetFinalPathNameByHandleW(f.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
        } as usize;
        if n == 0 || n >= buf.len() || std::ffi::OsString::from_wide(&buf[..n]) != file.as_os_str()
        {
            return Err("note path changed".into());
        }
        let mut raw = Vec::new();
        let mut reader = f.take(SCRIPT + 1);
        let mut chunk = [0u8; 16 * 1024];
        loop {
            if Instant::now() >= deadline.get() {
                return Err("execution budget exceeded".into());
            }
            let n = reader.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&chunk[..n]);
            if raw.len() > SCRIPT as usize {
                return Err("note too large".into());
            }
        }
        Ok(String::from_utf8(raw)?)
    }
}
pub(super) struct Vm {
    pub unload: bool,
    pub frame: Cell<Option<Instant>>,
    pub overrun: Cell<bool>,
    lua: Lua,
    pub host: Rc<RefCell<Host>>,
    deadline: Rc<Cell<Instant>>,
}
impl Vm {
    #[cfg(test)]
    pub fn new(package: Package, snapshot: Snapshot) -> mlua::Result<Self> {
        Self::load(package, snapshot, None)
    }
    pub fn load(
        package: Package,
        snapshot: Snapshot,
        frame: Option<Instant>,
    ) -> mlua::Result<Self> {
        let lua = Lua::new();
        lua.set_memory_limit(16 * 1024 * 1024)?;
        for k in [
            "os",
            "io",
            "debug",
            "require",
            "package",
            "load",
            "loadstring",
            "dofile",
            "loadfile",
            "getfenv",
            "setfenv",
            "collectgarbage",
            "coroutine",
            "pcall",
            "xpcall",
            "print",
        ] {
            lua.globals().raw_set(k, Value::Nil)?;
        }
        lua.sandbox(true)?;
        let deadline = Rc::new(Cell::new(Instant::now()));
        let limit = deadline.clone();
        let ticks = Cell::new(0u8);
        lua.set_interrupt(move |_| {
            let n = ticks.get().wrapping_add(1);
            ticks.set(n);
            if n == 0 && Instant::now() >= limit.get() {
                Err(E::runtime("execution budget exceeded"))
            } else {
                Ok(VmState::Continue)
            }
        });
        let host = Rc::new(RefCell::new(Host {
            bytes: serde_json::to_vec(&package.data)
                .map_err(E::external)?
                .len(),
            snapshot,
            package,
            last_nav: None,
            notices: Default::default(),
            previous: String::new(),
            memo: Default::default(),
            effects: vec![],
            commands: BTreeMap::new(),
            views: BTreeMap::new(),
            slots: BTreeMap::new(),
            events: Default::default(),
            loading: true,
            revoked: false,
            pending: Pending::default(),
            calls: 0,
            deadline: deadline.clone(),
        }));
        let mut vm = Self {
            unload: false,
            frame: Cell::new(frame),
            overrun: Cell::new(false),
            lua,
            host,
            deadline,
        };
        let api = vm.api()?;
        let chunk = vm
            .lua
            .load(&vm.host.borrow().package.script)
            .set_mode(mlua::ChunkMode::Text)
            .into_function()?;
        vm.call::<()>(chunk, ())?;
        vm.call::<()>(vm.lua.globals().raw_get("onload")?, api)?;
        vm.host.borrow_mut().loading = false;
        vm.unload = true;
        Ok(vm)
    }
    pub fn update_graph(&self, graph: &Arc<Graph>) {
        let mut host = self.host.borrow_mut();
        if !Arc::ptr_eq(&host.snapshot.graph, graph) {
            host.snapshot.graph = Arc::clone(graph);
            host.memo = Default::default();
            drop(host);
            self.lua.expire_registry_values();
        }
    }
    pub fn begin_frame(&self, deadline: Instant) {
        self.frame.set(Some(deadline));
        self.deadline.set(deadline);
        if let Ok(mut host) = self.host.try_borrow_mut() {
            host.calls = 0;
        }
    }
    pub fn exhausted(&self) -> bool {
        self.frame.get().is_some_and(|t| Instant::now() >= t)
            || self
                .host
                .try_borrow()
                .is_ok_and(|h| h.calls >= HOST_CALL_LIMIT)
    }
    pub fn call<T: mlua::FromLuaMulti>(
        &self,
        f: Function,
        args: impl mlua::IntoLuaMulti,
    ) -> mlua::Result<T> {
        if self.frame.get().is_none() {
            self.host.try_borrow_mut().map_err(E::external)?.calls = 0;
        }
        let now = Instant::now();
        let limit = now + call_budget();
        let effective = self.frame.get().map_or(limit, |end| end.min(limit));
        self.deadline.set(effective);
        if Instant::now() >= effective {
            self.overrun.set(true);
            return Err(E::runtime("execution budget exceeded"));
        }
        let result = f.call(args);
        self.overrun.set(
            now.elapsed() > Duration::from_millis(10) || Instant::now() >= self.deadline.get(),
        );
        result
    }
    pub fn render(&self, f: Function, name: &str) -> mlua::Result<Table> {
        let ctx = self.lua.create_table()?;
        ctx.raw_set("name", name)?;
        self.call(f, ctx)
    }
    pub fn argument(&self, v: &Json) -> mlua::Result<Value> {
        self.lua.to_value(v)
    }
    fn api(&self) -> mlua::Result<Table> {
        let lua = &self.lua;
        let api = lua.create_table()?;
        for group in [
            "commands",
            "ui",
            "events",
            "vault",
            "graph",
            "navigation",
            "search",
            "storage",
            "settings",
        ] {
            api.raw_set(group, lua.create_table()?)?
        }
        macro_rules! bind {
            ($group:literal,$name:literal,$perm:literal,|$l:ident,$h:ident,$a:ident:$ty:ty|$body:block) => {{
                let state = self.host.clone();
                api.raw_get::<Table>($group)?.raw_set(
                    $name,
                    lua.create_function(move |$l, $a: $ty| {
                        let mut state = state.try_borrow_mut().map_err(E::external)?;
                        let $h = &mut *state;
                        $h.check($perm)?;
                        let run = |$l: &Lua, $h: &mut Host, $a: $ty| $body;
                        let out = run($l, $h, $a);
                        if out.is_ok() {
                            $h.check_deadline()?;
                        }
                        out
                    })?,
                )?;
            }};
        }
        bind!("commands", "register", "ui.command", |_l, h, t: Table| {
            let id: String = t.raw_get("id")?;
            h.register(&id, h.commands.contains_key(&id))?;
            let key: Option<String> = t.raw_get("key")?;
            if key.as_deref().is_some_and(|k| {
                k.len() > 60 || commands::chord(k).is_none_or(|(m, _)| !m.command && !m.alt)
            }) {
                return Err(E::runtime("invalid shortcut"));
            }
            h.commands.insert(
                id,
                Command {
                    label: bounded(t.raw_get("label")?)?,
                    key,
                    run: t.raw_get("run")?,
                },
            );
            Ok(())
        });
        bind!("ui", "register_view", "ui.view", |_l, h, t: Table| {
            let id: String = t.raw_get("id")?;
            h.register(&id, h.views.contains_key(&id))?;
            h.views
                .insert(id, (bounded(t.raw_get("title")?)?, t.raw_get("render")?));
            Ok(())
        });
        bind!("ui", "register_slot", "ui.slot", |_l,
                                                 h,
                                                 args: (
            String,
            Function
        )| {
            let (id, f) = args;
            h.register(&id, h.slots.contains_key(&id))?;
            if !matches!(
                id.as_str(),
                "dashboard" | "sidebar" | "status" | "toolbar" | "reader" | "graph" | "metadata"
            ) {
                return Err(E::runtime("unknown slot"));
            }
            h.slots.insert(id, f);
            Ok(())
        });
        bind!("events", "on", "events.subscribe", |_l,
                                                   h,
                                                   args: (
            String,
            Function
        )| {
            let (id, f) = args;
            let event = match id.as_str() {
                "note_open" => Event::Note,
                "view_change" => Event::View,
                "graph_ready" => Event::Graph,
                "search" => Event::Search,
                _ => return Err(E::runtime("unknown event")),
            } as usize;
            h.register(&id, h.events[event].is_some())?;
            h.events[event] = Some(f);
            Ok(())
        });
        bind!("ui", "notify", "ui.notify", |_l,
                                            h,
                                            args: (
            String,
            Option<bool>
        )| {
            let msg = bounded(args.0)?;
            h.notices.retain(|t| t.elapsed() < Duration::from_secs(10));
            if h.notices.len() < 3 && (h.notices.is_empty() || h.previous != msg) {
                h.notices.push_back(Instant::now());
                h.effects.push(Effect::Notify(format!(
                    "{}: {msg}",
                    h.package.manifest.name
                )));
                h.previous = msg;
            }
            Ok(())
        });
        bind!(
            "navigation",
            "open_note",
            "navigation.open",
            |_l, h, path: String| {
                h.navigate(Effect::Note(bounded(path)?));
                Ok(())
            }
        );
        bind!(
            "navigation",
            "open_view",
            "navigation.open",
            |_l, h, name: String| {
                let name = bounded(name)?;
                let target = match name.as_str() {
                    "extensions" | "settings" => return Err(E::runtime("protected view")),
                    "home" | "network" | "graph" | "library" | "collections" | "database"
                    | "board" | "canvas" | "health" | "learning" => name,
                    _ if h.views.contains_key(&name) => format!("{}:{name}", h.package.manifest.id),
                    _ if name.split_once(':').is_some_and(|(id, k)| {
                        id == h.package.manifest.id && h.views.contains_key(k)
                    }) =>
                    {
                        name
                    }
                    _ => return Err(E::runtime("unknown or foreign view")),
                };
                h.navigate(Effect::View(target));
                Ok(())
            }
        );
        bind!("vault", "active_note", "vault.read", |_l, h, _a: ()| {
            Ok(h.snapshot
                .active
                .filter(|i| *i < h.snapshot.graph.notes)
                .map(|i| h.snapshot.graph.nodes[i].path.clone()))
        });
        bind!("vault", "stats", "vault.read", |l, h, _a: ()| {
            let g = &h.snapshot.graph;
            let t = l.create_table()?;
            t.raw_set("notes", g.notes)?;
            t.raw_set("links", g.links)?;
            t.raw_set("attachments", g.attachments)?;
            t.raw_set("missing", g.missing)?;
            Ok(t)
        });
        bind!("vault", "read_note", "vault.read", |_l, h, path: String| {
            read_note(&h.snapshot, &bounded(path)?, &h.deadline)
                .map_err(|e| E::runtime(e.to_string()))
        });
        bind!("vault", "list_notes", "vault.read", |l, h, _a: ()| {
            h.memoize(l, 0, |g, deadline| {
                build_bounded_sequence(
                    l,
                    deadline,
                    g.nodes
                        .iter()
                        .take(g.notes.min(2000))
                        .map(|n| n.path.as_str()),
                )
            })
        });
        for name in ["neighbors", "backlinks"] {
            let state = self.host.clone();
            api.raw_get::<Table>("graph")?.raw_set(
                name,
                lua.create_function(move |l, path: String| {
                    let mut h = state.try_borrow_mut().map_err(E::external)?;
                    h.check("graph.read")?;
                    let g = &h.snapshot.graph;
                    let path = bounded(path)?;
                    let ids = g
                        .path_id(&path)
                        .into_iter()
                        .flat_map(|i| {
                            let node = &g.nodes[i];
                            node.incoming
                                .iter()
                                .chain(node.outgoing.iter().filter(|_| name == "neighbors"))
                        })
                        .take(1000)
                        .map(|&i| g.nodes[i].path.as_str());
                    build_bounded_sequence(l, &h.deadline, ids)
                })?,
            )?;
        }
        bind!("graph", "orphans", "graph.read", |l, h, _a: ()| {
            h.memoize(l, 1, |g, deadline| {
                let mut paths = Vec::new();
                for (idx, n) in g.nodes.iter().take(g.notes).enumerate() {
                    if idx & 63 == 0 {
                        check_deadline(deadline)?;
                    }
                    if n.degree() == 0 {
                        paths.push(n.path.as_str());
                        if paths.len() >= 1000 {
                            break;
                        }
                    }
                }
                build_bounded_sequence(l, deadline, paths)
            })
        });
        bind!("graph", "tags", "graph.read", |l, h, _a: ()| {
            h.memoize(l, 2, |g, deadline| {
                let mut tags = BTreeSet::new();
                let mut seen = 0usize;
                'outer: for (idx, n) in g.nodes.iter().take(g.notes).enumerate() {
                    if idx & 63 == 0 {
                        check_deadline(deadline)?;
                    }
                    for tag in &n.info.tags {
                        tags.insert(tag.as_str());
                        seen += 1;
                        if seen >= 10000 {
                            break 'outer;
                        }
                    }
                }
                build_bounded_sequence(l, deadline, tags.into_iter().take(1000))
            })
        });
        bind!("search", "run", "search.run", |l, h, q: String| {
            let hits = search::plugin_hits(&h.snapshot.graph, &bounded(q)?).map_err(E::runtime)?;
            h.check_deadline()?;
            l.to_value(&hits)
        });
        bind!("settings", "get", "", |l, h, k: String| {
            match h.setting(&k) {
                Some(v) => l.to_value(v),
                None => Ok(Value::Nil),
            }
        });
        bind!("storage", "all", "storage.private", |l, h, _a: ()| {
            l.to_value(&h.package.data.storage)
        });
        bind!("storage", "get", "storage.private", |l, h, k: String| {
            match h.package.data.storage.get(&k) {
                Some(v) => l.to_value(v),
                None => Ok(Value::Nil),
            }
        });
        bind!("storage", "set", "storage.private", |_l,
                                                    h,
                                                    args: (
            String,
            Value
        )| {
            let (k, v) = args;
            if !key(&k) {
                return Err(E::runtime("invalid storage key"));
            }
            let value = json(v, 0, &mut (DATA as usize), &h.deadline)?;
            h.bytes = updated_size(h.bytes, &h.package.data.storage, &k, &value)
                .map_err(|e| E::runtime(e.to_string()))?;
            h.package.data.storage.insert(k.clone(), value.clone());
            h.pending.mark_storage(k, value);
            Ok(())
        });
        Ok(api)
    }
}
impl Drop for Vm {
    fn drop(&mut self) {
        if self.unload && self.host.try_borrow().is_ok_and(|h| !h.revoked) {
            // The previous UI frame may have ended long before shutdown.
            self.frame.set(None);
            if let Ok(Some(f)) = self.lua.globals().raw_get::<Option<Function>>("onunload") {
                let _ = self.call::<()>(f, ());
            }
        }
        if let Ok(mut h) = self.host.try_borrow_mut() {
            if h.loading {
                return;
            }
            let _ = h.flush(None);
        }
    }
}
