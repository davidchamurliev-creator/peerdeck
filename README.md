# Peerdeck

Децентрализованный P2P игровой лаунчер и открытый протокол подписанных источников (Download Sources) для DRM-free игр, open-source проектов, инди-релизов, модпаков и личных библиотек.

## Основные возможности

- **Добавление игр в 2 клика:** выбор локальной папки с игрой, автопоиск исполняемого файла, подпись Ed25519, zero-copy раздача прямо с диска без дублирования файлов.
- **Универсальный интернет-транспорт (`iroh` QUIC):** один постоянный Internet Share Code (`iroh:...`) работает через любые роутеры, мобильный 4G/5G и двойной CGNAT без проброса портов.
- **Быстрый LAN и BitTorrent P2P:** локальное прямое подключение по TCP на скорости гигабита + BitTorrent (uTP, UPnP, DHT BEP 44) для публичных источников.
- **Криптографическое доверие:** RFC 8785 JCS + Ed25519, кворум кураторов M-of-N, защита от откатов (`seq`), экстренный отзыв версий (`revocations.json`), проверка SHA-256 критичных файлов перед запуском.
- **Режим трея:** при закрытии окна WebView выгружается из памяти, а Rust-демон продолжает сидирование в фоне (~20-30 МБ RAM).
- **Автообновления:** встроенный Tauri 2 Updater с проверкой криптографической подписи релизов из GitHub Releases.

## Структура монорепозитория

- `crates/opendepot-spec`: схемы протокола и валидация безопасных путей.
- `crates/opendepot-trust`: канонизация JSON (RFC 8785), Ed25519, кворум M-of-N, отзывы и антиоткат.
- `crates/opendepot-store`: SQLite (WAL) и FTS5 поиск по каталогу.
- `crates/opendepot-p2p`: `iroh` QUIC интернет-транспорт, `librqbit` BitTorrent (uTP + UPnP), `mainline` DHT BEP 44.
- `crates/opendepot-runner`: проверка целостности перед запуском, трекинг времени в игре, пути сохранений.
- `crates/opendepot-cli`: CLI куратора и клиента (`peerdeck-cli`).
- `apps/desktop`: десктопное приложение **Peerdeck** на Tauri 2 + React 19 + TypeScript.
- `templates/flagship-source`: шаблон GitHub-репозитория источника для публикации на GitHub Pages.

## Сборка и выпуск релизов на GitHub

1. В настройках GitHub-репозитория (`Settings -> Secrets and variables -> Actions`) добавь секрет `TAURI_SIGNING_PRIVATE_KEY`.
2. Обнови версию в `Cargo.toml`, `apps/desktop/package.json` и `apps/desktop/src-tauri/tauri.conf.json`.
3. Поставь тег и отправь его в GitHub:
   ```bash
   git tag v0.1.0
   git push origin v0.1.0
   ```
4. Workflow [release.yml](.github/workflows/release.yml) автоматически соберет установщики для Windows (`.exe`, `.msi`), macOS (`.dmg`) и Linux (`.AppImage`, `.deb`), а также подпишет `latest.json` для автообновлений.
