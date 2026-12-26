# GameEngine

2D top-down multiplayer game engine with a visual level editor.

Две реализации с общим WebSocket-протоколом и форматом `level.json`:

- **Python** (оригинал): [`multiplayer_2d_engine/`](multiplayer_2d_engine/README.md) — pygame + websockets, Python-скрипты.
- **Rust** (порт): [`rust/`](rust/README.md) — macroquad + tokio, встроенный Rhai-скриптинг.

Rust-сервер, клиент и редактор можно смешивать с Python-версией: уровни и сетевые сообщения совместимы.

## Быстрый старт (Rust)

```bash
cd rust
cargo build --release
./target/release/game_engine server --localhost --port 8765
./target/release/game_engine client -m --host localhost --port 8765 --load-level ../multiplayer_2d_engine/level.json
./target/release/game_engine editor --load ../multiplayer_2d_engine/level.json
```
