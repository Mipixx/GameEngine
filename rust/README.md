# 2D Top-Down Multiplayer Game Engine — Rust port

Порт исходного Python-движка на Rust с сохранением **совместимости по WebSocket-протоколу и формату `level.json`**: Rust-сервер работает с Python-клиентом и наоборот, уровни mutually interchangeable.

## Сборка

```bash
cd rust
cargo build --release
```

Binary: `rust/target/release/game_engine` ( debug: `rust/target/debug/game_engine`).

Требования: Rust 1.75+, системный ALSA (`libasound.so.2`) для звука; `build.rs` автоматически подключает versioned ALSA-библиотеку, если не установлен `alsa-lib-devel`. Для графики требуется X11/Wayland. Шрифт с кириллицей ищется автоматически (`LiberationSans`/`DejaVuSans`).

## Запуск

```bash
# Сервер (по умолчанию ws://0.0.0.0:8765)
./game_engine server --public --port 8765 -v
./game_engine server --localhost --port 8765 --level path/to/level.json

# Клиент (одиночная игра)
./game_engine client --load-level ../multiplayer_2d_engine/level.json

# Клиент (мультиплеер)
./game_engine client -m --host localhost --port 8765 --name Player --load-level ../multiplayer_2d_engine/level.json

# Редактор уровней
./game_engine editor --load ../multiplayer_2d_engine/level.json

# Проверка соединения с сервером
./game_engine test-connection --host localhost --port 8765
```

`--help` выводит все флаги; имена флагов совместимы с Python-лаунчерами (`--multiplayer`/`-m`, `--load-level`, `--host`, `--port`, `--name`, `--width`, `--height`, `--public`, `--localhost`, `-v`).

## Управление

| Клавиша | Действие |
| --- | --- |
| `WASD` / стрелки | Движение |
| `Shift` | Бег (×2) |
| `T` / `Enter` | Чат (`/help /players /status /goto <имя> /tp <x> <y> /heal /speed <n> /level <файл>`) |
| `F5` | Перезагрузка скриптов |
| `M` | Звук вкл/выкл |
| `Esc` | Закрыть чат / выход |

Редактор: `Select` / `Create`, типы объектов (`Rectangle`, `Spawn`, `Wall`, `Heal`, `Damage`, `Killbrick`), `Save`, `Load`, `Grid`, `Delete`, `Export to JSON`; `WASD` — панорама, колесо/`+`/`-` — масштаб, `G` — сетка, `Del` — удалить выделенное.

## Скриптинг (Rhai вместо Python)

Клиент загружает `scripts/*.rhai` из текущей директории при старте и по `F5`. Файлы, начинающиеся с `_`, игнорируются. Доступные хуки:

```rhai
fn start(game) { game.notify("Привет!"); }
fn update(game, dt) { }
fn on_key(game, key) { }
fn on_chat(game, player_id, name, text) { }
fn on_event(game, event, data) { }
```

API объекта `game`: `chat(text)`, `notify(text, ...)`, `play_sound(name)`, `set_speed(v)`, `teleport(x, y)`, `fire_event(name, data)`, `time`, `connected`, `world_width()`, `world_height()`, `local_player()`, `players()`, `objects()`. Пример — `scripts/example.rhai`. После 5 ошибок в хуке скрипт выгружается до перезагрузки по `F5`.

## Форматы данных

- `level.json`: `{"world_width": 2000, "world_height": 2000, "objects": [ ... ]}` — объекты **массивом**.
- Сообщение сервера `game_state`: `{"type": "game_state", "players": {id: {...}}, "objects": {id: {...}}}` — объекты **картой по ID**.

Клиент принимает оба представления; имена полей и типы сообщений (`player_join`, `player_id`, `player_move`, `chat_message`, `script_event`, `spawn_point`, `player_leave`, `game_state`) совпадают с Python-версией.

## Тесты

```bash
cargo test
```

Покрывают совместимость JSON-форматов, хуки Rhai и полный цикл WebSocket-сервера (handshake, движение, чат-команды, ретрансляция событий, отключение).

## Структура

| Файл | Назначение |
| --- | --- |
| `src/main.rs` | CLI и запуск подкоманд |
| `src/model.rs` | Игроки, объекты, уровень, JSON-parse |
| `src/protocol.rs` | Константы и конструкторы сообщений |
| `src/server.rs` | WebSocket-сервер на tokio, чат-команды |
| `src/net.rs` | Мост tokio ↔ синхронный игровой цикл |
| `src/engine.rs` | Игровой клиент (macroquad) |
| `src/editor.rs` | Редактор уровней (macroquad) |
| `src/audio.rs` | Генерация WAV-звуков in-memory |
| `src/scripting.rs` | Встроенный Rhai-скриптинг |
| `build.rs` | Совместимость с system ALSA без `-devel` |
