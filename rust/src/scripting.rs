//! Client-side scripting (Roblox-like LocalScripts), powered by embedded Rhai.
//!
//! Scripts live in `scripts/*.rhai` and may define hooks:
//!   fn start(game) / fn update(game, dt) / fn on_key(game, key)
//!   fn on_chat(game, player_id, name, text) / fn on_event(game, name, data)
//!
//! `game` API: game.chat(text), game.notify(text), game.play_sound(name),
//! game.set_speed(v), game.teleport(x, y), game.fire_event(name, data),
//! game.time, game.players(), game.local_player(), game.objects(),
//! game.world_width(), game.world_height().

use rhai::{Dynamic, Engine, EvalAltResult, Map as RhaiMap, Scope, AST};
use serde_json::{Map as JsonMap, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

const MAX_ERRORS_BEFORE_UNLOAD: usize = 5;

#[derive(Default)]
pub struct ScriptBridge {
    pub time: f64,
    pub pending_events: Vec<(String, Value)>,
    pub remote_events: Vec<(String, String, Value)>, // (event, source, data)
    pub chat_out: Vec<String>,
    pub notifications: Vec<(String, f64)>,
    pub sounds: Vec<String>,
    pub speed_set: Option<f32>,
    pub teleport: Option<(f32, f32)>,
    pub local_player: Option<(f32, f32, f32, f32)>, // x, y, hp, max_hp
    pub players: Vec<(String, f32, f32, f32, f32)>,
    pub objects: Vec<(String, String, f32, f32, f32, f32)>,
    pub world: (f32, f32),
    pub connected: bool,
}

pub type SharedBridge = Arc<Mutex<ScriptBridge>>;

struct Script {
    name: String,
    ast: AST,
    errors: usize,
}

pub struct ScriptManager {
    engine: Engine,
    bridge: SharedBridge,
    scripts_dir: String,
    scripts: Vec<Script>,
    scope: Scope<'static>,
    started: bool,
    t0: std::time::Instant,
}

impl ScriptManager {
    pub fn new(scripts_dir: &str) -> Self {
        let bridge: SharedBridge = Arc::new(Mutex::new(ScriptBridge::default()));
        let mut engine = Engine::new();
        engine.register_type_with_name::<SharedBridge>("Game");

        {
            let b = bridge.clone();
            engine.register_get("time", move |_: &mut SharedBridge| b.lock().unwrap().time);
        }
        {
            let b = bridge.clone();
            engine.register_fn("chat", move |_: &mut SharedBridge, text: &str| {
                b.lock().unwrap().chat_out.push(text.to_string());
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("notify", move |_: &mut SharedBridge, text: &str| {
                b.lock().unwrap()
                    .notifications
                    .push((text.to_string(), 3.0));
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("play_sound", move |_: &mut SharedBridge, name: &str| {
                b.lock().unwrap().sounds.push(name.to_string());
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("set_speed", move |_: &mut SharedBridge, value: f64| {
                b.lock().unwrap().speed_set = Some(value as f32);
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("teleport", move |_: &mut SharedBridge, x: f64, y: f64| {
                b.lock().unwrap().teleport = Some((x as f32, y as f32));
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("fire_event", move |_: &mut SharedBridge, name: &str, data: Dynamic| {
                b.lock()
                    .unwrap()
                    .pending_events
                    .push((name.to_string(), dynamic_to_json(&data)));
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("fire_event", move |_: &mut SharedBridge, name: &str| {
                b.lock()
                    .unwrap()
                    .pending_events
                    .push((name.to_string(), Value::Null));
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("players", move |_: &mut SharedBridge| -> Dynamic {
                let b = b.lock().unwrap();
                let mut arr = Vec::new();
                for (id, x, y, hp, max_hp) in &b.players {
                    let mut m = RhaiMap::new();
                    m.insert("id".into(), Dynamic::from(id.clone()));
                    m.insert("x".into(), Dynamic::from(*x as f64));
                    m.insert("y".into(), Dynamic::from(*y as f64));
                    m.insert("hp".into(), Dynamic::from(*hp as f64));
                    m.insert("max_hp".into(), Dynamic::from(*max_hp as f64));
                    arr.push(Dynamic::from(m));
                }
                Dynamic::from(arr)
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("local_player", move |_: &mut SharedBridge| -> Dynamic {
                let b = b.lock().unwrap();
                match b.local_player {
                    Some((x, y, hp, max_hp)) => {
                        let mut m = RhaiMap::new();
                        m.insert("x".into(), Dynamic::from(x as f64));
                        m.insert("y".into(), Dynamic::from(y as f64));
                        m.insert("hp".into(), Dynamic::from(hp as f64));
                        m.insert("max_hp".into(), Dynamic::from(max_hp as f64));
                        Dynamic::from(m)
                    }
                    None => Dynamic::UNIT,
                }
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("objects", move |_: &mut SharedBridge| -> Dynamic {
                let b = b.lock().unwrap();
                let mut arr = Vec::new();
                for (id, kind, x, y, w, h) in &b.objects {
                    let mut m = RhaiMap::new();
                    m.insert("id".into(), Dynamic::from(id.clone()));
                    m.insert("object_type".into(), Dynamic::from(kind.clone()));
                    m.insert("x".into(), Dynamic::from(*x as f64));
                    m.insert("y".into(), Dynamic::from(*y as f64));
                    m.insert("width".into(), Dynamic::from(*w as f64));
                    m.insert("height".into(), Dynamic::from(*h as f64));
                    arr.push(Dynamic::from(m));
                }
                Dynamic::from(arr)
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("world_width", move |_: &mut SharedBridge| {
                b.lock().unwrap().world.0 as f64
            });
        }
        {
            let b = bridge.clone();
            engine.register_fn("world_height", move |_: &mut SharedBridge| {
                b.lock().unwrap().world.1 as f64
            });
        }

        Self {
            engine,
            bridge,
            scripts_dir: scripts_dir.to_string(),
            scripts: Vec::new(),
            scope: Scope::new(),
            started: false,
            t0: std::time::Instant::now(),
        }
    }

    pub fn bridge(&self) -> SharedBridge {
        self.bridge.clone()
    }

    pub fn load_all(&mut self) {
        std::fs::create_dir_all(&self.scripts_dir).ok();
        self.scripts.clear();
        let dir = Path::new(&self.scripts_dir);
        let mut paths: Vec<_> = match std::fs::read_dir(dir) {
            Ok(rd) => rd.filter_map(Result::ok).map(|e| e.path()).collect(),
            Err(_) => return,
        };
        paths.sort();
        for path in paths {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("script")
                .to_string();
            if path.extension().and_then(|s| s.to_str()) != Some("rhai") {
                continue;
            }
            if name.starts_with('_') {
                continue;
            }
            match self.engine.compile_file(path.clone()) {
                Ok(ast) => {
                    println!("[scripts] loaded '{name}' from {}", path.display());
                    self.scripts.push(Script { name, ast, errors: 0 });
                }
                Err(e) => eprintln!("[scripts] FAILED to load {}:\n{e}", path.display()),
            }
        }
        self.started = false;
        self.t0 = std::time::Instant::now();
    }

    pub fn reload_all(&mut self) {
        println!("[scripts] reloading...");
        self.load_all();
        self.start();
    }

    fn game_arg(&self) -> Dynamic {
        Dynamic::from(self.bridge.clone())
    }

    fn call_hook(&mut self, hook: &str, args: Vec<Dynamic>) {
        let mut all_args = Vec::with_capacity(args.len() + 1);
        all_args.push(self.game_arg());
        all_args.extend(args);

        let engine = &self.engine;
        let scope = &mut self.scope;
        for s in self.scripts.iter_mut() {
            if let Err(e) = engine.call_fn::<()>(scope, &s.ast, hook, all_args.clone()) {
                if !e.to_string().contains("Function not found") {
                    Self::record_error(s, hook, &e);
                }
            }
        }
    }

    pub fn start(&mut self) {
        self.t0 = std::time::Instant::now();
        self.bridge.lock().unwrap().time = 0.0;
        self.call_hook("start", Vec::new());
        self.started = true;
    }

    pub fn update(&mut self, dt: f64) {
        if !self.started {
            self.start();
        }
        let elapsed = self.t0.elapsed().as_secs_f64();
        self.bridge.lock().unwrap().time = elapsed;
        self.call_hook("update", vec![Dynamic::from(dt)]);
    }

    pub fn on_key(&mut self, key: &str) {
        self.call_hook("on_key", vec![Dynamic::from(key.to_string())]);
    }

    pub fn on_chat(&mut self, player_id: &str, name: &str, text: &str) {
        self.call_hook(
            "on_chat",
            vec![
                Dynamic::from(player_id.to_string()),
                Dynamic::from(name.to_string()),
                Dynamic::from(text.to_string()),
            ],
        );
    }

    pub fn on_network_event(&mut self, event: &str, _source: &str, data: Value) {
        self.call_hook(
            "on_event",
            vec![Dynamic::from(event.to_string()), json_to_dynamic(&data)],
        );
    }

    fn record_error(script: &mut Script, hook: &str, err: &Box<EvalAltResult>) {
        script.errors += 1;
        eprintln!("[scripts] error in {}.{hook}(): {err}", script.name);
        if script.errors >= MAX_ERRORS_BEFORE_UNLOAD {
            eprintln!(
                "[scripts] '{}' unloaded after {} errors",
                script.name, script.errors
            );
            script.ast = AST::empty();
        }
    }

    pub fn drain_pending_events(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.bridge.lock().unwrap().pending_events)
    }

    pub fn drain_remote_events(&self) -> Vec<(String, String, Value)> {
        std::mem::take(&mut self.bridge.lock().unwrap().remote_events)
    }
}

fn dynamic_to_json(d: &Dynamic) -> Value {
    if d.is_unit() || d.is::<()>() {
        Value::Null
    } else if let Ok(b) = d.as_bool() {
        Value::Bool(b)
    } else if let Ok(i) = d.as_int() {
        Value::from(i)
    } else if let Ok(f) = d.as_float() {
        serde_json::Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null)
    } else if d.is_string() {
        Value::String(d.to_string())
    } else if let Some(arr) = d.clone().try_cast::<rhai::Array>() {
        Value::Array(arr.iter().map(dynamic_to_json).collect())
    } else if let Some(map) = d.clone().try_cast::<RhaiMap>() {
        let mut out = JsonMap::new();
        for (k, v) in map {
            out.insert(k.to_string(), dynamic_to_json(&v));
        }
        Value::Object(out)
    } else {
        Value::String(d.to_string())
    }
}

fn json_to_dynamic(v: &Value) -> Dynamic {
    match v {
        Value::Null => Dynamic::UNIT,
        Value::Bool(b) => Dynamic::from(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Dynamic::from(i)
            } else {
                Dynamic::from(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => Dynamic::from(s.clone()),
        Value::Array(arr) => Dynamic::from(
            arr.iter()
                .map(json_to_dynamic)
                .collect::<Vec<Dynamic>>(),
        ),
        Value::Object(map) => {
            let mut out = RhaiMap::new();
            for (k, val) in map {
                out.insert(k.clone().into(), json_to_dynamic(val));
            }
            Dynamic::from(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rhai_hooks_drive_bridge() {
        let dir = std::env::temp_dir().join(format!("ge_scripts_test_{}", short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("main.rhai"),
            r#"
            fn start(game) {
                game.notify("hello");
            }
            fn update(game, dt) {
                game.set_speed(250.0);
                game.teleport(123.0, 456.0);
                game.fire_event("ping", #{ "t": game.time });
            }
            fn on_chat(game, player_id, name, text) {
                game.chat(name + ": " + text);
            }
            "#,
        )
        .unwrap();

        let mut mgr = ScriptManager::new(dir.to_str().unwrap());
        mgr.load_all();
        mgr.start();
        mgr.on_chat("p1", "Alice", "hi");
        mgr.update(0.016);

        let b = mgr.bridge();
        let bridge = b.lock().unwrap();
        assert_eq!(bridge.notifications.len(), 1);
        assert_eq!(bridge.notifications[0].0, "hello");
        assert_eq!(bridge.chat_out, vec!["Alice: hi"]);
        assert_eq!(bridge.speed_set, Some(250.0));
        assert_eq!(bridge.teleport, Some((123.0, 456.0)));
        assert_eq!(bridge.pending_events.len(), 1);
        assert_eq!(bridge.pending_events[0].0, "ping");

        std::fs::remove_dir_all(&dir).ok();
    }

    fn short_id() -> String {
        format!(
            "{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )
    }
}
