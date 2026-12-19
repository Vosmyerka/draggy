# DRAGGY — ATS / ETS2 Telemetry Race Tracker & Live Timing

Высокопроизводительная система хронометража, прозрачный оверлей (аналог Dragy + F1 Live Timing) и сервер гонок для **American Truck Simulator** и **Euro Truck Simulator 2** (Convoy и TruckersMP) поверх официального Telemetry SDK (`scs-sdk-plugin`).

## Структура монорепозитория

- `crates/core` — ядро телеметрии (`Local\SCSTelemetry`), 2D-геометрия пересечения ворот с линейной интерполяцией (~1–2 мс), движки `DragEngine` / `CircuitEngine`, `AntiCheatMonitor`, `TrackRecorder`, Mock-генераторы и WebSocket-протокол.
- `apps/server` — сервер Live Timing (`draggy-server`: Axum + Tokio + WebSockets + SQLite WAL + Discord Webhook). Работает как отдельный бинарник для VPS и как встраиваемый локальный сервер внутри клиента.
- `apps/client` — десктопный клиент и прозрачный click-through HUD-оверлей (Tauri v2 + Svelte 5 + Tailwind CSS v4) с 120 Гц потоком телеметрии, хоткеем `F9` для перетаскивания HUD и автоустановкой `scs-telemetry.dll`.
- `tracks/` — примеры JSON-конфигураций трасс (`ats_drag_quarter_mile.json`, `ats_circuit_demo.json`).

## Запуск и сборка (Windows)

### 1. Тесты всего рабочего пространства
```powershell
cargo test --workspace
```

### 2. Отдельный сервер Live Timing (для VPS / локальной сети)
```powershell
$env:DRAGGY_BIND = "0.0.0.0:7878"
$env:DRAGGY_DB = "draggy.db"
# Опционально — отправка итогов в Discord:
# $env:DRAGGY_DISCORD_WEBHOOK = "https://discord.com/api/webhooks/..."
cargo run --release -p draggy-server
```

### 3. Десктопный клиент + HUD-оверлей
```powershell
cd apps/client
npm install
npm run tauri dev
```
Для работы оверлея поверх игры переведите ATS / ETS2 в режим **Borderless Windowed (Без рамки)**.
Нажмите **`F9`** в любой момент, чтобы переключить режим перетаскивания окна HUD (по умолчанию оверлей `click-through` и не перехватывает клики мыши).
