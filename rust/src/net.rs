//! Async WebSocket client bridged to the synchronous macroquad game loop.

use crate::model::{objects_from_value, players_from_value, GameObject, Player};
use crate::protocol;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc};
use std::time::Duration;
use tokio::sync::mpsc as tokio_mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::connect_async;

#[derive(Debug)]
pub enum NetCommand {
    Move(f32, f32),
    Chat(String),
    FireEvent(String, Value),
    Disconnect,
}

#[derive(Debug)]
pub enum NetEvent {
    Connected(String),
    Disconnected,
    Players(HashMap<String, Player>),
    Objects(Vec<GameObject>),
    Chat {
        player_id: String,
        name: String,
        message: String,
    },
    ScriptEvent {
        event: String,
        data: Value,
        source: String,
    },
    SpawnPoint(f32, f32),
    PlayerLeave(String),
}

pub struct NetworkHandle {
    commands: std_mpsc::Sender<NetCommand>,
    events: std_mpsc::Receiver<NetEvent>,
    connected: Arc<AtomicBool>,
}

impl NetworkHandle {
    /// Connects to the server and waits until `player_id` is received.
    pub fn connect(host: &str, port: u16, name: &str) -> Option<(Self, String)> {
        let host = host.to_string();
        let name = name.to_string();
        let (cmd_tx, cmd_rx) = std_mpsc::channel::<NetCommand>();
        let (event_tx, event_rx) = std_mpsc::channel::<NetEvent>();
        let connected = Arc::new(AtomicBool::new(false));
        let connected_flag = connected.clone();

        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    eprintln!("[net] runtime error: {e}");
                    let _ = event_tx.send(NetEvent::Disconnected);
                    return;
                }
            };
            rt.block_on(run_client(host, port, name, cmd_rx, event_tx, connected_flag));
        });

        // Wait for the handshake result (max 5 s for local servers).
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match event_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(NetEvent::Connected(id)) => return Some((Self { commands: cmd_tx, events: event_rx, connected }, id)),
                Ok(_) => continue,
                Err(std_mpsc::RecvTimeoutError::Timeout) => {
                    if std::time::Instant::now() > deadline {
                        let _ = cmd_tx.send(NetCommand::Disconnect);
                        return None;
                    }
                }
                Err(std_mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    pub fn poll_events(&self) -> Vec<NetEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.events.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn send_move(&self, x: f32, y: f32) {
        let _ = self.commands.send(NetCommand::Move(x, y));
    }

    pub fn send_chat(&self, text: &str) {
        let _ = self.commands.send(NetCommand::Chat(text.to_string()));
    }

    pub fn fire_event(&self, name: &str, data: Value) {
        let _ = self
            .commands
            .send(NetCommand::FireEvent(name.to_string(), data));
    }

    pub fn disconnect(&self) {
        let _ = self.commands.send(NetCommand::Disconnect);
    }
}

async fn run_client(
    host: String,
    port: u16,
    name: String,
    cmd_rx: std_mpsc::Receiver<NetCommand>,
    event_tx: std_mpsc::Sender<NetEvent>,
    connected: Arc<AtomicBool>,
) {
    let uri = format!("ws://{host}:{port}");
    let (ws, _) = match connect_async(&uri).await {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("[net] connection to {uri} failed: {e}");
            let _ = event_tx.send(NetEvent::Disconnected);
            return;
        }
    };
    let (mut sink, mut stream) = ws.split();
    if sink
        .send(Message::Text(protocol::to_string(&protocol::join_msg(&name)).into()))
        .await
        .is_err()
    {
        let _ = event_tx.send(NetEvent::Disconnected);
        return;
    }

    let first = tokio::time::timeout(
        Duration::from_secs(protocol::JOIN_TIMEOUT_SECS),
        stream.next(),
    )
    .await;
    let player_id = match first {
        Ok(Some(Ok(Message::Text(text)))) => match serde_json::from_str::<Value>(&text) {
            Ok(data) if protocol::str_field(&data, "type") == "player_id" => {
                protocol::str_field(&data, "id").to_string()
            }
            _ => return,
        },
        _ => {
            eprintln!("[net] timeout waiting for player_id");
            return;
        }
    };
    connected.store(true, Ordering::Relaxed);
    println!("Connected as player {player_id}");
    let _ = event_tx.send(NetEvent::Connected(player_id.clone()));

    let (tokio_cmd_tx, mut tokio_cmd_rx) = tokio_mpsc::unbounded_channel::<NetCommand>();
    std::thread::spawn(move || {
        while let Ok(cmd) = cmd_rx.recv() {
            if tokio_cmd_tx.send(cmd).is_err() {
                break;
            }
        }
    });

    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let msg: Value = match serde_json::from_str(&text) {
                            Ok(v) => v,
                            Err(_) => continue,
                        };
                        let ev = parse_event(&msg);
                        let is_disconnect = matches!(ev, Some(NetEvent::Disconnected));
                        if let Some(ev) = ev {
                            if event_tx.send(ev).is_err() {
                                break;
                            }
                        }
                        if is_disconnect {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(e)) => {
                        eprintln!("[net] receive error: {e}");
                        break;
                    }
                    _ => {}
                }
            }
            cmd = tokio_cmd_rx.recv() => {
                match cmd {
                    Some(NetCommand::Move(x, y)) => {
                        let m = protocol::move_msg(&player_id, x, y);
                        if sink.send(Message::Text(protocol::to_string(&m).into())).await.is_err() { break; }
                    }
                    Some(NetCommand::Chat(text)) => {
                        let m = protocol::chat_msg(&player_id, &name, &text);
                        if sink.send(Message::Text(protocol::to_string(&m).into())).await.is_err() { break; }
                    }
                    Some(NetCommand::FireEvent(event, data)) => {
                        let m = protocol::script_event_msg(&event, data);
                        if sink.send(Message::Text(protocol::to_string(&m).into())).await.is_err() { break; }
                    }
                    Some(NetCommand::Disconnect) | None => {
                        let _ = sink.send(Message::Close(None)).await;
                        break;
                    }
                }
            }
        }
    }
    connected.store(false, Ordering::Relaxed);
    let _ = event_tx.send(NetEvent::Disconnected);
}

fn parse_event(msg: &Value) -> Option<NetEvent> {
    match protocol::str_field(msg, "type") {
        "player_update" | "game_state" => {
            let players = msg.get("players").map(players_from_value).unwrap_or_default();
            let objects = msg
                .get("objects")
                .map(objects_from_value)
                .unwrap_or_default();
            if !players.is_empty() {
                return Some(NetEvent::Players(players));
            }
            if !objects.is_empty() {
                return Some(NetEvent::Objects(objects));
            }
            None
        }
        "player_leave" => Some(NetEvent::PlayerLeave(
            protocol::str_field(msg, "player_id").to_string(),
        )),
        "chat_message" => Some(NetEvent::Chat {
            player_id: protocol::str_field(msg, "player_id").to_string(),
            name: protocol::str_field(msg, "name").to_string(),
            message: protocol::str_field(msg, "message").to_string(),
        }),
        "script_event" => Some(NetEvent::ScriptEvent {
            event: protocol::str_field(msg, "event").to_string(),
            data: msg.get("data").cloned().unwrap_or(Value::Null),
            source: protocol::str_field(msg, "source").to_string(),
        }),
        "spawn_point" => Some(NetEvent::SpawnPoint(
            protocol::f32_field(msg, "x", 1000.0),
            protocol::f32_field(msg, "y", 1000.0),
        )),
        _ => None,
    }
}
