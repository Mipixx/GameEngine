//! Shared data model. JSON layout is compatible with the original Python engine.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const DEFAULT_WORLD: f32 = 2000.0;
pub const PLAYER_RADIUS: f32 = 20.0;
pub const DEFAULT_SPAWN: (f32, f32) = (1000.0, 1000.0);

fn default_world() -> f32 {
    DEFAULT_WORLD
}
fn default_speed() -> f32 {
    200.0
}
fn default_hp() -> f32 {
    100.0
}
fn default_id() -> String {
    short_uuid()
}

pub fn short_uuid() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Player {
    #[serde(default = "default_id")]
    pub id: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub color: [u8; 3],
    #[serde(default = "default_speed")]
    pub speed: f32,
    #[serde(default = "default_hp")]
    pub hp: f32,
    #[serde(default = "default_hp")]
    pub max_hp: f32,
}

impl Player {
    pub fn from_json(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }
}

pub type Properties = Map<String, Value>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameObject {
    #[serde(default = "default_id")]
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub object_type: String,
    #[serde(default)]
    pub properties: Properties,
}

impl GameObject {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }

    pub fn color(&self) -> [u8; 3] {
        if let Some(c) = self.properties.get("color") {
            if let Some(arr) = c.as_array() {
                if arr.len() >= 3 {
                    return [
                        arr[0].as_f64().unwrap_or(100.0) as u8,
                        arr[1].as_f64().unwrap_or(100.0) as u8,
                        arr[2].as_f64().unwrap_or(100.0) as u8,
                    ];
                }
            }
        }
        type_color(&self.object_type)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }

    pub fn is_solid(&self) -> bool {
        matches!(
            self.object_type.as_str(),
            "wall" | "rectangle" | "block" | "solid"
        ) && self
            .properties
            .get("solid")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }
}

pub fn type_color(object_type: &str) -> [u8; 3] {
    match object_type {
        "rectangle" => [100, 100, 100],
        "wall" => [130, 110, 90],
        "block" => [150, 120, 80],
        "spawn" => [80, 200, 120],
        "heal" => [80, 220, 100],
        "damage" => [230, 160, 40],
        "killbrick" => [230, 50, 50],
        "checkpoint" => [80, 160, 255],
        _ => [100, 100, 100],
    }
}

/// Level file format (`level.json`): objects is an array.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Level {
    #[serde(default = "default_world")]
    pub world_width: f32,
    #[serde(default = "default_world")]
    pub world_height: f32,
    #[serde(default)]
    pub objects: Vec<GameObject>,
}

impl Level {
    pub fn load(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read {path}: {e}"))?;
        serde_json::from_str(&text).map_err(|e| format!("invalid level JSON in {path}: {e}"))
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize level: {e}"))?;
        std::fs::write(path, text).map_err(|e| format!("failed to write {path}: {e}"))
    }

    /// Convert to the server's `objects` map keyed by object ID.
    pub fn objects_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        for obj in &self.objects {
            map.insert(obj.id.clone(), obj.to_json());
        }
        map
    }

    pub fn find_spawn(&self) -> (f32, f32) {
        for obj in &self.objects {
            if obj.object_type == "spawn" {
                return (obj.x + obj.width / 2.0, obj.y + obj.height / 2.0);
            }
        }
        (self.world_width / 2.0, self.world_height / 2.0)
    }
}

/// Objects from a `game_state` message may be a map (Rust/Python server) or an array.
pub fn objects_from_value(v: &Value) -> Vec<GameObject> {
    let values: Vec<Value> = if let Some(map) = v.as_object() {
        map.values().cloned().collect()
    } else if let Some(arr) = v.as_array() {
        arr.clone()
    } else {
        Vec::new()
    };
    values.iter().filter_map(GameObject::from_json).collect()
}

pub fn players_from_value(v: &Value) -> std::collections::HashMap<String, Player> {
    let mut out = std::collections::HashMap::new();
    if let Some(map) = v.as_object() {
        for (id, val) in map {
            if let Some(p) = Player::from_json(val) {
                out.insert(id.clone(), p);
            }
        }
    }
    out
}

pub fn f64_prop(props: &Properties, key: &str, default: f64) -> f64 {
    props
        .get(key)
        .and_then(Value::as_f64)
        .unwrap_or(default)
}

/// Python-style `{:g}` number formatting.
pub fn fmt_g(v: f32) -> String {
    let s = format!("{v:.2}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() { "0".to_string() } else { trimmed.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn level_json_compatibility() {
        let raw = json!({
            "world_width": 2000,
            "world_height": 1500,
            "objects": [
                { "id": "a1", "x": 100, "y": 200, "width": 50, "height": 50,
                  "object_type": "spawn", "properties": {} },
                { "id": "a2", "x": 300, "y": 400, "width": 100, "height": 20,
                  "object_type": "heal", "properties": { "amount": 25, "cooldown": 2.0 } }
            ]
        });
        let text = serde_json::to_string(&raw).unwrap();
        let level: Level = serde_json::from_str(&text).unwrap();
        assert_eq!(level.world_width, 2000.0);
        assert_eq!(level.objects.len(), 2);
        assert_eq!(level.find_spawn(), (125.0, 225.0));
        assert_eq!(level.objects[1].color(), [80, 220, 100]);

        // Server `game_state` uses an object map keyed by ID.
        let state_objs = level.objects_map();
        assert_eq!(state_objs.len(), 2);
        let parsed = objects_from_value(&Value::Object(state_objs));
        assert_eq!(parsed.len(), 2);
        assert!(parsed.iter().any(|o| o.id == "a1" && o.contains(110.0, 210.0)));
    }

    #[test]
    fn player_deserialization_defaults() {
        let p = Player::from_json(&json!({
            "name": "Mipix", "x": 10.5, "y": 20.5, "color": [0, 255, 0]
        }))
        .unwrap();
        assert_eq!(p.speed, 200.0);
        assert_eq!(p.hp, 100.0);
        assert_eq!(p.max_hp, 100.0);
        assert!(!p.id.is_empty());
    }
}
