//! JSON protocol helpers. Wire format matches the original Python server/client.

use serde_json::{json, Value};

pub const JOIN_TIMEOUT_SECS: u64 = 30;
pub const BROADCAST_INTERVAL_SECS: f64 = 0.1;
pub const READ_TIMEOUT_SECS: f64 = 0.5;

pub fn player_id_msg(id: &str) -> Value {
    json!({ "type": "player_id", "id": id })
}

pub fn join_msg(name: &str) -> Value {
    json!({ "type": "player_join", "name": name })
}

pub fn move_msg(player_id: &str, x: f32, y: f32) -> Value {
    json!({ "type": "player_move", "player_id": player_id, "x": x, "y": y })
}

pub fn chat_msg(player_id: &str, name: &str, message: &str) -> Value {
    json!({
        "type": "chat_message",
        "player_id": player_id,
        "name": name,
        "message": message
    })
}

pub fn script_event_msg(event: &str, data: Value) -> Value {
    json!({ "type": "script_event", "event": event, "data": data })
}

pub fn spawn_point_msg(x: f32, y: f32) -> Value {
    json!({ "type": "spawn_point", "x": x, "y": y })
}

pub fn str_field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn f32_field(v: &Value, key: &str, default: f32) -> f32 {
    v.get(key).and_then(Value::as_f64).unwrap_or(default as f64) as f32
}

pub fn to_string(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}
