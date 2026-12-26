//! WebSocket multiplayer server (tokio + tokio-tungstenite).
//! Wire protocol is compatible with the original Python `server/game_server.py`.

use crate::model::{short_uuid, Level, DEFAULT_SPAWN};
use crate::protocol;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{accept_async, WebSocketStream};

type OutTx = mpsc::UnboundedSender<Message>;

pub struct ServerPlayer {
    pub id: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub color: [u8; 3],
    pub hp: f32,
    pub max_hp: f32,
    tx: OutTx,
}

impl ServerPlayer {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "x": self.x,
            "y": self.y,
            "color": self.color,
            "hp": self.hp,
            "max_hp": self.max_hp,
        })
    }
}

pub struct ServerState {
    pub players: HashMap<String, ServerPlayer>,
    pub game_objects: Map<String, Value>,
    pub level_name: String,
}

impl ServerState {
    fn new() -> Self {
        Self {
            players: HashMap::new(),
            game_objects: Map::new(),
            level_name: String::new(),
        }
    }

    fn spawn(&self) -> (f32, f32) {
        for obj in self.game_objects.values() {
            if obj.get("object_type").and_then(Value::as_str) == Some("spawn") {
                let x = obj.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let y = obj.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let w = obj.get("width").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let h = obj.get("height").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                return (x + w / 2.0, y + h / 2.0);
            }
        }
        DEFAULT_SPAWN
    }
}

pub struct GameServer {
    host: String,
    port: u16,
    state: Arc<Mutex<ServerState>>,
    broadcast_interval: Duration,
    verbose: bool,
}

impl GameServer {
    pub fn new(host: impl Into<String>, port: u16, verbose: bool) -> Self {
        Self {
            host: host.into(),
            port,
            state: Arc::new(Mutex::new(ServerState::new())),
            broadcast_interval: Duration::from_secs_f64(protocol::BROADCAST_INTERVAL_SECS),
            verbose,
        }
    }

    pub fn load_level_file(&self, path: &str) -> Result<Level, String> {
        let level = Level::load(path)?;
        {
            let mut state = self.state.lock().unwrap();
            state.game_objects = level.objects_map();
            state.level_name = path.to_string();
        }
        let spawn = level.find_spawn();
        println!(
            "[level] loaded '{path}': {} objects, spawn=({:.0}, {:.0})",
            level.objects.len(),
            spawn.0,
            spawn.1
        );
        let state = self.state.clone();
        tokio::spawn(async move {
            broadcast(&state, protocol::spawn_point_msg(spawn.0, spawn.1), &[]).await;
        });
        Ok(level)
    }

    pub async fn run(&self) -> Result<(), String> {
        let addr: SocketAddr = format!("{}:{}", self.host, self.port)
            .parse()
            .map_err(|e| format!("invalid address {}:{}: {e}", self.host, self.port))?;
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| format!("failed to bind {addr}: {e}"))?;

        println!("Starting server on ws://{addr}");
        println!("Server started! Press Ctrl+C to stop.");

        let state = self.state.clone();
        let interval = self.broadcast_interval;
        tokio::spawn(async move {
            loop {
                sleep(interval).await;
                send_game_state(&state).await;
            }
        });

        loop {
            match listener.accept().await {
                Ok((stream, peer)) => {
                    let state = self.state.clone();
                    let verbose = self.verbose;
                    tokio::spawn(async move {
                        if verbose {
                            println!("[debug] connection from {peer}");
                        }
                        handle_connection(stream, state).await;
                    });
                }
                Err(e) => eprintln!("[server] accept error: {e}"),
            }
        }
    }
}

async fn broadcast(state: &Arc<Mutex<ServerState>>, msg: Value, exclude: &[String]) {
    let text = protocol::to_string(&msg);
    let targets: Vec<(String, OutTx)> = {
        let st = state.lock().unwrap();
        st.players
            .iter()
            .filter(|(id, _)| !exclude.contains(id))
            .map(|(id, p)| (id.clone(), p.tx.clone()))
            .collect()
    };
    let mut dead = Vec::new();
    for (id, tx) in targets {
        if tx.send(Message::Text(text.clone().into())).is_err() {
            dead.push(id);
        }
    }
    if !dead.is_empty() {
        unregister(state, &dead).await;
    }
}

async fn unregister(state: &Arc<Mutex<ServerState>>, player_ids: &[String]) {
    let mut removed = Vec::new();
    {
        let mut st = state.lock().unwrap();
        for id in player_ids {
            if let Some(p) = st.players.remove(id) {
                removed.push(p.name);
                println!("Player {} ({id}) left", removed.last().unwrap());
            }
        }
    }
    for id in player_ids {
        Box::pin(broadcast(
            state,
            json!({ "type": "player_leave", "player_id": id }),
            &[],
        ))
        .await;
    }
}

async fn register(
    state: &Arc<Mutex<ServerState>>,
    tx: OutTx,
    player_name: &str,
) -> String {
    let player_id = short_uuid();
    let color = [
        rand::random::<u8>().max(50),
        rand::random::<u8>().max(50),
        rand::random::<u8>().max(50),
    ];
    let (sx, sy) = {
        let mut st = state.lock().unwrap();
        let (sx, sy) = st.spawn();
        st.players.insert(
            player_id.clone(),
            ServerPlayer {
                id: player_id.clone(),
                name: player_name.to_string(),
                x: sx,
                y: sy,
                color,
                hp: 100.0,
                max_hp: 100.0,
                tx: tx.clone(),
            },
        );
        (sx, sy)
    };
    println!("Player {player_name} ({player_id}) joined at ({sx:.0}, {sy:.0})");
    let _ = tx.send(Message::Text(
        protocol::to_string(&protocol::player_id_msg(&player_id)).into(),
    ));
    broadcast(
        state,
        json!({ "type": "player_join", "player": {
            "id": player_id, "name": player_name, "x": sx, "y": sy,
            "color": color, "hp": 100.0, "max_hp": 100.0
        }}),
        &[player_id.clone()],
    )
    .await;
    player_id
}

async fn send_game_state(state: &Arc<Mutex<ServerState>>) {
    let msg = {
        let st = state.lock().unwrap();
        let players: Map<String, Value> = st
            .players
            .iter()
            .map(|(id, p)| (id.clone(), p.to_json()))
            .collect();
        json!({
            "type": "game_state",
            "players": players,
            "objects": st.game_objects,
        })
    };
    broadcast(state, msg, &[]).await;
}

async fn respawn_player(state: &Arc<Mutex<ServerState>>, player_id: &str) {
    let spawn = {
        let mut st = state.lock().unwrap();
        let s = st.spawn();
        if let Some(p) = st.players.get_mut(player_id) {
            p.hp = p.max_hp;
            p.x = s.0;
            p.y = s.1;
            Some(s)
        } else {
            None
        }
    };
    if spawn.is_some() {
        broadcast(
            state,
            json!({ "type": "player_respawn", "player_id": player_id }),
            &[],
        )
        .await;
    }
}

async fn handle_plugin_command(state: &Arc<Mutex<ServerState>>, caller: &str, data: &Value) {
    let action = protocol::str_field(data, "action");
    let target = protocol::str_field(data, "player_id");
    let target = if target.is_empty() { caller } else { target };
    let amount = protocol::f32_field(data, "amount", 10.0);

    let should_respawn = {
        let mut st = state.lock().unwrap();
        match st.players.get_mut(target) {
            Some(p) => match action {
                "damage" => {
                    p.hp = (p.hp - amount).max(0.0);
                    p.hp <= 0.0
                }
                "heal" => {
                    p.hp = (p.hp + amount).min(p.max_hp);
                    false
                }
                "teleport" => {
                    p.x = protocol::f32_field(data, "x", p.x);
                    p.y = protocol::f32_field(data, "y", p.y);
                    false
                }
                "set_spawn" => {
                    p.x = protocol::f32_field(data, "x", 1000.0);
                    p.y = protocol::f32_field(data, "y", 1000.0);
                    p.hp = p.max_hp;
                    false
                }
                _ => false,
            },
            None => false,
        }
    };
    if should_respawn {
        respawn_player(state, target).await;
    }
}

async fn handle_chat(state: &Arc<Mutex<ServerState>>, player_id: &str, text: &str) -> bool {
    let text = text.trim();
    if !text.starts_with('/') {
        return false;
    }
    let parts: Vec<&str> = text.split_whitespace().collect();
    let cmd = parts.first().copied().unwrap_or("").to_lowercase();

    let tx = state
        .lock()
        .unwrap()
        .players
        .get(player_id)
        .map(|p| p.tx.clone());
    let reply = |msg_text: String| {
        if let Some(tx) = &tx {
            let _ = tx.send(Message::Text(
                protocol::to_string(&protocol::chat_msg("server", "Server", &msg_text)).into(),
            ));
        }
    };

    match cmd.as_str() {
        "/help" => reply(
            "Команды: /help /players /status /goto <имя> /tp <x> <y> /heal /speed <n> /level <файл.json>"
                .to_string(),
        ),
        "/players" => {
            let (count, names) = {
                let st = state.lock().unwrap();
                let names: Vec<String> = st.players.values().map(|p| p.name.clone()).collect();
                (names.len(), names.join(", "))
            };
            reply(format!("Игроки ({count}): {names}"));
        }
        "/status" => {
            let st = state.lock().unwrap();
            reply(format!(
                "Игроков: {}, объектов: {}, уровень: {}",
                st.players.len(),
                st.game_objects.len(),
                if st.level_name.is_empty() {
                    "нет"
                } else {
                    &st.level_name
                }
            ));
        }
        "/goto" if parts.len() > 1 => {
            let target = parts[1..].join(" ").to_lowercase();
            let found = {
                let st = state.lock().unwrap();
                st.players
                    .values()
                    .find(|p| p.name.to_lowercase().starts_with(&target))
                    .map(|p| (p.name.clone(), p.x, p.y))
            };
            if let Some((name, x, y)) = found {
                handle_plugin_command(
                    state,
                    player_id,
                    &json!({ "action": "teleport", "x": x, "y": y }),
                )
                .await;
                reply(format!("Телепорт к {name}"));
            } else {
                reply("Игрок не найден".to_string());
            }
        }
        "/tp" if parts.len() > 2 => match (parts[1].parse::<f32>(), parts[2].parse::<f32>()) {
            (Ok(x), Ok(y)) => {
                handle_plugin_command(
                    state,
                    player_id,
                    &json!({ "action": "teleport", "x": x, "y": y }),
                )
                .await;
                reply(format!("Телепорт на ({}, {})", crate::model::fmt_g(x), crate::model::fmt_g(y)));
            }
            _ => reply("Использование: /tp <x> <y>".to_string()),
        },
        "/heal" => {
            handle_plugin_command(
                state,
                player_id,
                &json!({ "action": "heal", "amount": 999 }),
            )
            .await;
            reply("Вы вылечены".to_string());
        }
        "/speed" if parts.len() > 1 => match parts[1].parse::<f32>() {
            Ok(v) => {
                if let Some(tx) = &tx {
                    let _ = tx.send(Message::Text(
                        protocol::to_string(&protocol::script_event_msg("set_speed", json!(v))).into(),
                    ));
                }
                reply(format!("Скорость -> {} (установите локально)", crate::model::fmt_g(v)));
            }
            Err(_) => reply("Использование: /speed <число>".to_string()),
        },
        "/level" if parts.len() > 1 => {
            let path = parts[1..].join(" ");
            // Load synchronously so errors are reported reliably.
            match Level::load(&path) {
                Ok(level) => {
                    let spawn = level.find_spawn();
                    {
                        let mut st = state.lock().unwrap();
                        st.game_objects = level.objects_map();
                        st.level_name = path.clone();
                    }
                    broadcast(state, protocol::spawn_point_msg(spawn.0, spawn.1), &[]).await;
                    reply(format!("Уровень '{path}' загружен для всех игроков"));
                }
                Err(e) => {
                    eprintln!("[level] failed to load {path}: {e}");
                    reply(format!("Не удалось загрузить '{path}'"));
                }
            }
        }
        _ => reply(format!("Неизвестная команда: {cmd}. Напишите /help")),
    }
    true
}

async fn handle_connection(stream: TcpStream, state: Arc<Mutex<ServerState>>) {
    let ws: WebSocketStream<TcpStream> = match accept_async(stream).await {
        Ok(ws) => ws,
        Err(e) => {
            eprintln!("[server] websocket handshake failed: {e}");
            return;
        }
    };
    let (mut sink, mut stream) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Message>();

    // First message must be player_join within 30 seconds.
    let first = timeout(
        Duration::from_secs(protocol::JOIN_TIMEOUT_SECS),
        stream.next(),
    )
    .await;
    let player_id = match first {
        Ok(Some(Ok(Message::Text(text)))) => match serde_json::from_str::<Value>(&text) {
            Ok(data) if protocol::str_field(&data, "type") == "player_join" => {
                let name = protocol::str_field(&data, "name");
                let name = if name.is_empty() { "Unknown" } else { name };
                register(&state, tx.clone(), name).await
            }
            _ => return,
        },
        _ => {
            println!("Connection timeout waiting for initial message");
            return;
        }
    };

    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let data: Value = match serde_json::from_str(&text) {
                            Ok(v) => v,
                            Err(_) => {
                                println!("Invalid JSON from {player_id}");
                                continue;
                            }
                        };
                        match protocol::str_field(&data, "type") {
                            "player_move" => {
                                if protocol::str_field(&data, "player_id") == player_id {
                                    let x = protocol::f32_field(&data, "x", 0.0);
                                    let y = protocol::f32_field(&data, "y", 0.0);
                                    let mut st = state.lock().unwrap();
                                    if let Some(p) = st.players.get_mut(&player_id) {
                                        p.x = x;
                                        p.y = y;
                                    }
                                }
                            }
                            "chat_message" => {
                                let text = protocol::str_field(&data, "message").to_string();
                                if !handle_chat(&state, &player_id, &text).await {
                                    let name = {
                                        let st = state.lock().unwrap();
                                        st.players.get(&player_id).map(|p| p.name.clone())
                                            .unwrap_or_else(|| "?".to_string())
                                    };
                                    let short: String = text.chars().take(200).collect();
                                    broadcast(
                                        &state,
                                        protocol::chat_msg(&player_id, &name, &short),
                                        &[],
                                    ).await;
                                }
                            }
                            "script_event" => {
                                let event = protocol::str_field(&data, "event").to_string();
                                let payload = data.get("data").cloned().unwrap_or(Value::Null);
                                broadcast(
                                    &state,
                                    json!({
                                        "type": "script_event",
                                        "event": event,
                                        "data": payload,
                                        "source": player_id,
                                    }),
                                    &[],
                                ).await;
                            }
                            "plugin_command" => {
                                handle_plugin_command(&state, &player_id, &data).await;
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = sink.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(e)) => {
                        eprintln!("[server] connection error ({player_id}): {e}");
                        break;
                    }
                    _ => {}
                }
            }
            out = rx.recv() => {
                match out {
                    Some(msg) => {
                        if sink.send(msg).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            _ = sleep(Duration::from_secs_f64(protocol::READ_TIMEOUT_SECS)) => {}
        }
    }

    unregister(&state, &[player_id]).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::connect_async;

    async fn free_port() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().port()
    }

    async fn recv_json<S>(stream: &mut futures_util::stream::SplitStream<WebSocketStream<S>>) -> Value
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        loop {
            match tokio::time::timeout(Duration::from_secs(2), stream.next())
                .await
                .expect("recv timed out")
            {
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    if v.get("type").and_then(Value::as_str) != Some("script_event")
                        || v.get("event").and_then(Value::as_str) != Some("set_speed")
                    {
                        return v;
                    }
                }
                other => panic!("unexpected ws frame: {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn handshake_move_chat_events_and_leave() {
        let port = free_port().await;
        let srv = Arc::new(GameServer::new("127.0.0.1", port, false));
        let srv_task = tokio::spawn({
            let srv = srv.clone();
            async move { srv.run().await.unwrap(); }
        });
        sleep(Duration::from_millis(100)).await;

        let (ws1, _) = connect_async(format!("ws://127.0.0.1:{port}"))
            .await
            .unwrap();
        let (mut sink1, mut stream1) = ws1.split();
        sink1
            .send(Message::Text(protocol::to_string(&protocol::join_msg("Alice")).into()))
            .await
            .unwrap();
        let id_msg = recv_json(&mut stream1).await;
        assert_eq!(id_msg["type"], "player_id");
        let id1 = id_msg["id"].as_str().unwrap().to_string();

        let (ws2, _) = connect_async(format!("ws://127.0.0.1:{port}"))
            .await
            .unwrap();
        let (mut sink2, mut stream2) = ws2.split();
        sink2
            .send(Message::Text(protocol::to_string(&protocol::join_msg("Bob")).into()))
            .await
            .unwrap();
        let id2_msg = recv_json(&mut stream2).await;
        assert_eq!(id2_msg["type"], "player_id");
        let _id2 = id2_msg["id"].as_str().unwrap().to_string();

        // Alice receives Bob's join broadcast.
        let join = recv_json(&mut stream1).await;
        assert_eq!(join["type"], "player_join");
        assert_eq!(join["player"]["name"], "Bob");

        // Move Alice and confirm server broadcasts authoritative position.
        sink1
            .send(Message::Text(protocol::to_string(&protocol::move_msg(&id1, 321.0, 654.0)).into()))
            .await
            .unwrap();
        let mut moved = false;
        for _ in 0..20 {
            let state = recv_json(&mut stream1).await;
            if state["type"] == "game_state" {
                if let Some(p) = state["players"].get(&id1) {
                    if p["x"].as_f64() == Some(321.0) && p["y"].as_f64() == Some(654.0) {
                        moved = true;
                        break;
                    }
                }
            }
        }
        assert!(moved, "server did not broadcast moved position");

        // Chat command /tp <x> <y>
        sink1
            .send(Message::Text(protocol::to_string(&protocol::chat_msg(&id1, "Alice", "/tp 42 43")).into()))
            .await
            .unwrap();
        let mut got_reply = false;
        for _ in 0..20 {
            let m = recv_json(&mut stream1).await;
            if m["type"] == "chat_message" && m["name"] == "Server" {
                assert!(m["message"].as_str().unwrap().contains("Телепорт на"));
                got_reply = true;
                break;
            }
        }
        assert!(got_reply, "no /tp reply from server");

        // Plain chat is broadcast to Bob.
        sink1
            .send(Message::Text(protocol::to_string(&protocol::chat_msg(&id1, "Alice", "hello")).into()))
            .await
            .unwrap();
        let mut got_chat = false;
        for _ in 0..20 {
            let m = recv_json(&mut stream2).await;
            if m["type"] == "chat_message" && m["message"] == "hello" {
                got_chat = true;
                break;
            }
        }
        assert!(got_chat, "chat not broadcast");

        // script_event relay includes source.
        sink1
            .send(Message::Text(
                protocol::to_string(&protocol::script_event_msg("test_event", json!({"n": 7}))).into(),
            ))
            .await
            .unwrap();
        let mut got_event = false;
        for _ in 0..20 {
            let m = recv_json(&mut stream2).await;
            if m["type"] == "script_event" && m["event"] == "test_event" {
                assert_eq!(m["source"], id1);
                assert_eq!(m["data"]["n"], 7);
                got_event = true;
                break;
            }
        }
        assert!(got_event, "script_event not relayed");

        // Closing Alice triggers player_leave for Bob.
        sink1.send(Message::Close(None)).await.unwrap();
        let mut got_leave = false;
        for _ in 0..20 {
            let m = recv_json(&mut stream2).await;
            if m["type"] == "player_leave" && m["player_id"] == id1 {
                got_leave = true;
                break;
            }
        }
        assert!(got_leave, "player_leave not broadcast");

        srv_task.abort();
    }
}

