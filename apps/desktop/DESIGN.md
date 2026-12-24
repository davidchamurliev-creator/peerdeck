# Peerdeck UI Design Specification (1-to-1 PlayStation 5 OS, Zero AI-Slop)

## 1. Hard Anti-Neurodesign Bans (Automatic Rejection)
- BANNED colors: no Tailwind indigo (`#6366f1`, `#4f46e5`), no neon cyan (`#38bdf8`, `#06b6d4`), no purple-to-blue gradients, no colored glowing box-shadows.
- BANNED clutter: no card-inside-card boxes, no bordered badge soup, no colored left-edge accent strips, no status dots on every list item, no decorative emojis.
- BANNED home screen metadata: NEVER show file size (`4.28 GB`), install path (`E:\Games\...`), platform strings (`windows-x64`), license tags, quorum numbers (`1/1`), or technical network strings (`LAN Direct`, `iroh:...`) above the fold on the Home Screen.
- BANNED home screen host controls: NEVER show `Add Game`, `Scan Folder`, or `Share This PC` buttons on the `Games` Home Screen. Those belong exclusively inside the `Host` tab.
- BANNED punctuation: zero middle dots, zero em-dashes, zero en-dashes.

## 2. Authentic PlayStation 5 Color & Typography System
- Canvas: pure deep obsidian `#0a0b0e`.
- Backdrop scrim: clean neutral dark directional gradient (`linear-gradient(90deg, rgba(10,11,14,0.88) 0%, rgba(10,11,14,0.45) 48%, rgba(10,11,14,0.12) 100%)` combined with bottom vignette `linear-gradient(0deg, rgba(10,11,14,0.92) 0%, rgba(10,11,14,0.2) 55%, rgba(10,11,14,0.35) 100%)`). When scrolled into Game Hub, use a lighter directional scrim so full-bleed game artwork stays clearly visible behind every card row.
- PS5 Midnight Welcome Hub backdrop (`obsidian` key, displayed as `PS5 Midnight`): deep monochrome obsidian base (`#07080c` to `#13161f`) layered with ultra-subtle cool silver-white volumetric light ribbons (`rgba(255,255,255,0.06)` to `rgba(218,226,240,0.09)`) using smooth GPU-composited slow drift disabled under `prefers-reduced-motion: reduce`.
- Translucent matte surfaces: `rgba(20, 22, 28, 0.64)` to `rgba(20, 22, 28, 0.72)` with `backdrop-filter: blur(24px)` and subtle `1px solid rgba(255,255,255,0.08)` hairlines.
- Text hierarchy: primary `#f5f6f8`, secondary `rgba(255,255,255,0.62)`, muted `rgba(255,255,255,0.38)`.
- Focus ring: crisp pure white `2.5px solid #ffffff` (or `2px solid #ffffff` on hub cards and top bar tabs) with `2px-3px` outline-offset and subtle dark shadow (`0 12px 32px rgba(0,0,0,0.55)`).
- Primary CTA pill: pure white `#ffffff` background, `#0a0b0e` text, `999px` radius, subtle scale `1.02` on hover.
- Secondary icon buttons: circular button matching `--ps-cta-height`, `rgba(255,255,255,0.12)` background, `backdrop-filter: blur(20px)`, brightens to `rgba(255,255,255,0.22)` on hover, zero colored borders.
- Typography: system humanist sans (`-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif`). Use Light (`300`) weight for large titles, widget figures, hero stats, and clock, Regular (`400`) for subtitles and section headers, Medium (`500`) for CTA buttons and active tabs.

## 3. Proportional Scaling & Widescreen Safe Stage
- Full-bleed background canvas (`.ps-backdrop-layer`) remains edge-to-edge (`position: fixed; inset: 0;`).
- Foreground layout stages (`.ps-topbar`, `.ps-home`, `.ps-host-inner`, `.ps-overlay-header`, `.ps-overlay-body`) sit inside a centered widescreen-safe stage (`width: 100%; max-width: min(100%, calc(100vh * 1.98)); margin-inline: auto;`) so 16:9 fills cleanly while 21:9 and 32:9 ultrawides center harmoniously over full-bleed artwork.
- Fluid proportional tokens scale cleanly from the `960x640` minimum window up to 4K displays:
  - `--ps-pad-x: clamp(24px, 3.6vw, 64px)`
  - `--ps-topbar-height: clamp(68px, 8.6vh, 96px)`
  - `--ps-tile-idle: clamp(86px, min(7.2vw, 12.2vh), 144px)`
  - `--ps-tile-selected: clamp(112px, min(9.4vw, 16vh), 188px)`
  - `--ps-hero-title-size: clamp(32px, min(3.1vw, 5.2vh), 58px)`
  - `--ps-cta-height: clamp(42px, 5.4vh, 56px)`

## 4. Exact 1-to-1 PlayStation 5 Home Screen Anatomy (`Games` View)
- Viewport: `100vh`, `overflow: hidden`, fluid safe padding (`--ps-pad-x`).
- 3-Tier Spatial Vertical Navigation across 5 focus zones (`topbar`, `rail`, `actions`, `hub`, `welcome`) with full keyboard and gamepad parity:
  - `topbar`: 8 focusable items (`Games`, `Host`, `Search`, `Downloads`, `Friends`, `Trophies`, `Settings`, `Control Center`); `ArrowDown` or `Escape` returns to `rail`.
  - `rail`: `ArrowUp` enters `topbar`; `ArrowLeft`/`ArrowRight` moves tiles; `ArrowDown` enters `welcome` on Welcome tile or `actions` on Store, Library, or Game tiles; `Enter` quick-activates.
  - `actions`: `ArrowLeft`/`ArrowRight` switches between Primary CTA and Secondary circle button (`More` or `+`); `ArrowUp` or `Escape` returns to `rail`; `ArrowDown` on a Game tile expands into `hub`.
  - `hub`: card-by-card 2D navigation across all 6 horizontal Game Hub card rows; `ArrowUp` from row 0 or `Escape` collapses back to `actions`.
  - `welcome`: 2D grid navigation across visible widgets and `Edit Widgets` using computed grid column count; `ArrowUp` from top row or `Escape` returns to `rail`.
- Top Bar (`--ps-topbar-height`):
  - Left: only 2 quiet tabs (`Games`, `Host`). Active tab `#ffffff` weight `500`, inactive `rgba(255,255,255,0.5)` weight `300`.
  - Right: optional active search filter chip with clear `X` when filtered, minimal monochrome icons with zero boxes/borders (Search, Downloads with tiny crisp white dot only when active or update ready, Friends, Trophies, Settings, Control Center), and light-weight clock (`12:55`).
- Upper-Left Tile Rail (horizontal scrollable strip with smooth snap):
  - Tile 0 (ALWAYS far left): **Store** tile (`--ps-tile-idle` square idle, `--ps-tile-selected` focused, `16px` radius, clean matte `#16181f` surface with crisp white shopping bag icon and quiet label below only when focused).
  - Tile 1: **Welcome Hub** tile (clean minimal monochrome hub icon inside `.ps-tile-system`, caption `Welcome` when focused). Default initial focus whenever at least 1 source or game exists; falls back to `Store` only when completely empty.
  - Tiles 2..N: Unified game tiles deduplicated by `(source_id, game_id)` and strictly sorted:
    1. Installed games with `last_played_at` descending (most recently played sits immediately at index 2, right next to Welcome Hub; launching any game immediately promotes it to index 2).
    2. Installed games without `last_played_at`, alphabetical by title.
    3. Uninstalled catalog games from connected sources, alphabetical by title.
    Clean square `--ps-tile-idle -> --ps-tile-selected` rounded (`16px`) artwork tiles with ZERO text/badges stamped over artwork (only a tiny subtle translucent download-arrow icon in bottom-right corner if not yet installed, or thin white bottom progress line if downloading).
  - Final Tile (far right): **Game Library** tile (4-square grid icon) opening full collection/filter grid.
- Lower Hero Row (`.ps-home-lower`, horizontal flex row `justify-content: space-between; align-items: flex-end; gap: 32px;`):
  - When **Store tile** is focused:
    - Heading: `Store`
    - If 0 sources connected: single clean inline bar (`Paste a link or friend code...`) + white pill **`Connect`**. One paste and Enter immediately fills the Home rail with games.
    - If 1+ sources connected: short quiet line (`N games ready from M sources`) + white pill **`Open Store`** + round **`+`** button to quickly paste another link.
  - When **Welcome Hub tile** is focused:
    - Calm customizable PS5 Welcome Hub widget grid directly beneath the rail with generous whitespace and translucent matte cards (`rgba(20, 22, 28, 0.64)`, `backdrop-filter: blur(24px)`).
    - Top-right unobtrusive **`Edit Widgets`** pill toggles widget visibility, left/right order, and Welcome Hub backdrop (`PS5 Midnight`, `Latest Game Art`, `Minimal Mist`, or `Custom Image` uploaded locally, canvas-resized to max 1920px JPEG, and persisted in `localStorage`), persisted to `localStorage`.
    - 7 toggleable widgets: Storage, Friends Online, Trophies, Downloads and Network, Media Gallery, Controller and System, Quick Store and Sources.
  - When a **Game tile** is focused (above the fold):
    - Bottom-left:
      - Heading: Game Title (`--ps-hero-title-size`, weight `300`, tight tracking).
      - Action Row (ONLY 2 controls):
        1. Primary white pill: **`Play`** (if installed), **`Download`** (if from Store and not installed; starts immediately if 1 drive, or opens minimal Drive Picker if 2+ drives), **`Downloading 42%`** / **`Paused 42%`** (with clean white fill progress bar), or muted red **`Unavailable`** (if revoked).
        2. Single circular **`More`** button (`MoreHorizontal` icon) opening a clean PS5 floating menu (`max-height: min(420px, calc(100vh - 150px))`) with full keyboard and gamepad navigation across secondary actions (`Properties`, `Saves`, `Trophies`, `Screenshots`, `Notes`, `Mods`, `Storage and Move`, `Verify Files`, `Trust and Security`, `Uninstall`).
    - Bottom-right (`.ps-hero-stats-hud`, ONLY when `activeGame.installed`):
      - Borderless monochrome PS5 stats block with ZERO boxes, ZERO borders, ZERO backgrounds:
        - **PLAYED**: muted uppercase label (`11px`, `letter-spacing: 0.1em`) + light-weight formatted playtime (`14h 20m`, `45m`, or `Not played`).
        - **TROPHIES** (shown when `trophies_total > 0`): muted uppercase label + crisp completion percentage (`XX%`) + monochrome trophy icon and `unlocked / total`.
    - Real Peeking Game Hub Row:
      - Directly below `.ps-home-lower`, `<GameHubSection>` remains mounted for the active game so the top `~54px` of the real first row of Game Hub cards peeks naturally along the bottom edge of the viewport with a subtle bottom edge gradient fade. Clicking the peeking row, scrolling mouse wheel down, or pressing `ArrowDown` from `actions` expands instantaneously with zero loading flash.
  - When **Game Library tile** is focused:
    - Heading: `Game Library` + white pill **`Open Library`**.

## 5. Authentic PlayStation 5 Game Hub Vertical Scroll-Down
- Triggered on any focused Game tile via `ArrowDown` from `actions`, Gamepad D-pad Down, mouse wheel down, or clicking the real peeking cards along the bottom edge.
- Exited back to the Home `actions` zone via `ArrowUp` on row 0, `Escape`, Gamepad Back (`O`/`B`), mouse wheel up at top, or clicking the compact header Back button.
- Hero stage collapses smoothly; a compact sticky top-left game header appears (`44px` rounded square cover icon + clean medium game title on the left, compact Play/Download pill + More circle + Back pill on the right).
- Full-bleed game artwork remains clearly visible behind the entire scrolled Game Hub using a gentle directional translucent scrim rather than solid opaque black blocks.
- 6 clean horizontal card rows with quiet section headers, crisp pure white `2px solid #ffffff` hover/focus rings, card-by-card arrow/gamepad navigation, and translucent dark bottom caption strips:
  1. **Overview and Playtime**: Playtime, Last Played, 14-Day Activity Sparkbar (14 vertical hairline bars showing recent session hours and count), Version and Status, and Cloud P2P Saves with 1-click sync.
  2. **Trophies**: Completion summary card and horizontal trophy cards with subtle metallic tier icons.
  3. **Screenshots**: 16:9 media cards with translucent dark bottom caption bars and fullscreen lightbox preview.
  4. **Mods and Add-ons**: Square add-on cards with name, version, and clean enable/disable switch.
  5. **Friends**: Friends or Circle members playing this title or currently online.
  6. **Notes and Verification**: Pinned game note preview and curator trust / file verification actions.

## 6. User-Lazy Flows
- **Consumer Flow (1 paste -> Play):** Open app -> focus starts on `Welcome` (or `Store` if completely empty) -> paste ONE link, `iroh:...` code, or Hydra JSON URL -> hit Enter -> games index cleanly and appear in the Store and Home rail -> select any game -> click **`Install`** -> click **`Play`**.
- **High-Scale Virtualized Store & Multi-Source Sheet:**
  - `StoreView` virtualizes poster grid rows with `@tanstack/react-virtual` and responsive `ResizeObserver` columns (scaling across 960px, 1280px, 1440p, 4K, and ultrawide) backed by paginated `search_store_catalog` queries (150ms search debounce, infinite pagination, quiet total count, calm monochrome source chips with `JSON` label for external catalogs, and monochrome sort/genre selectors).
  - Visible poster rows lacking artwork automatically batch-hydrate up to 12 titles via `hydrate_store_metadata` (220ms debounce) and patch cover/hero artwork in place without layout shifts.
  - Selecting any Store title opens `StoreGameSheet`, a monochrome PS5 modal featuring a full-bleed hero backdrop with dark scrim, quiet `Verified Peerdeck` or `External Source` indicator, quiet monochrome Developer, Release Date, and Metacritic score row, a horizontal 16:9 Official Screenshots Carousel with fullscreen lightbox preview, a 1-click primary white pill (`Install`, `Play`, or `Downloading XX%` / `Paused XX%`), and borderless translucent download option rows (`Verified Swarm`, `Magnet`, `Direct`) with per-row 1-click install and full keyboard/gamepad navigation.
- **Host Flow (`Host` top tab only):** Clean separated studio screen with Share Code (`iroh:...`) 1-click copy, `+ Add Game`, `Scan Folder`, shared games management (artwork/unshare), and active upload peers.
- **Settings (`Settings` gear):** Clean PS5-style left-menu + right-panel overlay housing `Storage` (multi-drive manager), `Downloads`, `Updates`, `System` (autostart, tray unload, Auto-Capture Trophy Souvenirs toggle, UI Sound Effects toggle and volume slider, SteamGridDB key, and Portable Backup JSON export, clipboard copy, and restore).
- **Executable Auto-Detection (`Properties -> General`):** Single-click `Auto-Detect Executable` button calls `rescan_installed_game_executable` to rebind the primary game binary after running external installers.

## 7. Control Center Dock, Procedural Audio Engine, and Game Library
- **PS5 Control Center Bottom Dock (`ControlCenter.tsx`):**
  - Floating monochrome obsidian pill dock anchored bottom-center (`rgba(18, 20, 26, 0.86)`, `backdrop-filter: blur(28px)`, `1px solid rgba(255,255,255,0.12)` hairline, crisp `#ffffff` focus ring).
  - Opened via `Tab` (when not typing in a text field and no modal is open) or the monochrome Control Center button in `TopNavBar`.
  - Houses 8 monochrome dock actions: `Home` (jumps to Welcome Hub), `Switcher` (floating 3-game recently played strip with 1-click launch), `Downloads` (crisp white active indicator dot), `Friends` (monochrome online count), `Trophies` (opens the PS5 Trophy Showcase), `Sound` (1-click UI sound mute toggle), `Controller` (connected gamepad name or `Keyboard and Mouse`), and `Settings`.
  - Registers with `App.tsx`'s `localOverlayRef` so keyboard arrows, Enter, Escape, Tab, and Gamepad D-pad, Confirm, and Back operate cleanly.
- **Procedural PS5 Audio Engine (`utils/sound.ts`):**
  - Pure Web Audio API synthesis with zero external audio assets and lazy `AudioContext` initialization on first user gesture; safely no-ops when muted or unavailable.
  - Persists `{ enabled, volume }` in `localStorage` under `peerdeck.sound.v1` (default `{ enabled: true, volume: 0.35 }`) and syncs live between `Settings -> System` and the Control Center dock.
  - Synthesizes four subtle tactile sounds: `playFocusTick` (~32ms filtered sine+triangle click at 520Hz to 360Hz), `playConfirmChime` (~95ms warm dual harmonic 587Hz + 880Hz), `playBackTick` (~55ms soft downward 420Hz to 240Hz click), and `playTrophyUnlock` (~480ms ascending 3-note crystalline shimmer triggered automatically by `showTrophyToast`).
- **Upgraded Game Library (`AllGamesView.tsx`):**
  - Monochrome PS5 filter strip with `All`, `Installed`, `Favorites`, `Seeding` (active seeding transfers or local shares), and dynamic custom collection pills derived from `installedGames[].collections`.
  - Monochrome sort selector (`Recently Played`, `Playtime`, `A-Z`, `Trophies`) paired with quiet per-card playtime or trophy progress subtitle and a 1-click monochrome Favorite star toggle on installed poster cards, preserving full 2D keyboard and gamepad grid navigation.

## 8. Trophy Showcase, Playtime Analytics, Souvenirs, Adaptive Prompt Bar, and Portable Backup
- **PS5 Trophy Showcase & Platinum Hall (`TrophiesShowcaseModal.tsx`):**
  - Accessible from the Welcome Hub Trophies widget, Top Bar Trophies button, Control Center dock, and Game Hub Trophies header.
  - Features a light-weight PS5 Trophy Level banner with progress bar to the next level and subtle metallic Platinum, Gold, Silver, and Bronze totals.
  - Three keyboard/gamepad navigable tabs (`Games`, `Platinum Hall`, `Recent Unlocks`) showing per-game completion bars, 100% Platinum completions, and recent trophy unlocks with real icons and rarity percentages. Selecting any entry opens that title's trophy view.
- **Friend Trophy Comparison (`FriendsModal.tsx`):**
  - Each friend row offers a quiet `Trophies` action calling `get_friend_trophy_summary` and expanding a monochrome inline summary (`Level X, Y Platinums, Z Trophies` or `Offline` when unreachable).
- **Playtime Analytics (`GameHubSection.tsx`):**
  - Overview and Playtime fetches 14-day session analytics via `get_playtime_analytics` and displays a monochrome 14-Day Activity Sparkbar with recent hours and session totals.
- **Auto-Capture Trophy Souvenirs & Portable Backup (`SettingsModal.tsx -> System`):**
  - `Auto-Capture Trophy Souvenirs` persists `auto_capture_souvenirs` in `AppSettings` to automatically capture screenshot moments when trophies unlock.
  - `Portable Backup` exports Peerdeck settings, sources (Peerdeck and external JSON), and game profiles (launch options, favorites, collections, and notes) via `export_peerdeck_backup` as a downloadable `peerdeck-backup-YYYY-MM-DD.json` file (or clipboard JSON) and restores via `import_peerdeck_backup` with full state refresh.
- **Adaptive Bottom-Right Controller Prompt Bar (`PSPromptBar.tsx`):**
  - Frosted dark obsidian floating pill (`rgba(10, 11, 14, 0.78)`, `backdrop-filter: blur(14px)`, `border: 1px solid rgba(255,255,255,0.08)`, `pointer-events: none`) at bottom-right adapting glyphs automatically to connected input hardware (`X`/`O`/`Options` for PlayStation controllers, `A`/`B`/`Menu` for Xbox controllers, and `Enter`/`Esc`/`Tab` for keyboard) with context-aware navigation hints. Automatically hides while `DownloadsDrawer` is open and keeps 64px safe bottom clearance across scrollable overlays and the peeking Game Hub strip.
- **Vite & React.lazy Code-Splitting (`vite.config.ts`, `App.tsx`):**
  - Splits `react`/`react-dom` (`vendor-react`), `lucide-react` (`vendor-icons`), and `@tanstack/react-virtual` (`vendor-virtual`) while lazy-loading secondary views and modals via `React.lazy` and `Suspense` so every production chunk stays well under 500 kB with zero chunk-size warnings.

## 9. Wave 11-13 Intelligence, Transfer Telemetry, Repack Filtering, and Big Picture Polish
- **Live Magnet Seeders & Smart Repack File Picker (`StoreGameSheet.tsx`):**
  - Queries `probe_magnet_health` in the background when download options load, displays quiet monochrome seeder counts next to magnet entries, and automatically ranks live seeded magnets above dead ones while keeping Verified Peerdeck Swarm first.
  - Each magnet option provides a subtle `Files` pill calling `inspect_external_torrent_files` to expand an inline monochrome file checklist with per-file checkboxes, optional language pack indicators, a `Smart Filter (Skip extra voices)` toggle, live selected vs skipped byte totals, and an `Install Selected` action passing `onlyFiles` to `install_external_game`.
- **Rich Steam Intelligence (`StoreGameSheet.tsx`):**
  - Displays Steam review score percentages, summaries, and review counts alongside Controller Support, Developer, Release Date, and Metacritic score.
  - Shows a quiet `Watch Trailer` pill opening an inline monochrome video overlay when `trailer_url` is available, plus a collapsible side-by-side `System Requirements` section (Minimum and Recommended).
- **Live Monochrome Network Speed Graph (`DownloadsDrawer.tsx`):**
  - Samples aggregate download and upload speeds every second across a rolling 60-sample window and renders a pure-monochrome SVG sparkline area chart (crisp white download line with soft fill, silver upload line) showing current speeds, peak download throughput, and total remaining ETA.
- **Pre-Flight Disk Space Verification (`InstallDialog.tsx`):**
  - Queries `check_install_disk_space` whenever the destination drive changes, displaying remaining free space after installation and clear monochrome warnings when free space or extraction headroom is tight.
- **Bulk URL & Local JSON Catalog Import (`StoreView.tsx`):**
  - Detects multi-line URL pastes in the Store connect bar to batch-import via `add_external_sources_bulk` and provides an `Import .json File` button calling `import_local_json_source`.
- **Cross-Platform Compatibility Runner Selector (`GamePropertiesModal.tsx`):**
  - Loads detected macOS and Linux runners via `list_compat_runners` (CrossOver, Whisky, Wine, Steam Proton, GE-Proton) alongside `Native` and `Auto (Best Available Runner)`.
- **Fullscreen Big Picture Mode & EN/RU Localization (`App.tsx`, `ControlCenter.tsx`, `SettingsModal.tsx`, `utils/i18n.ts`):**
  - Press `F11` or trigger the `Fullscreen` dock button in `ControlCenter` to toggle native Tauri or browser fullscreen mode.
  - Supports `auto`, `en`, and `ru` interface languages in `Settings -> System` and persists the `smart_repack_filter` repack preference in `Settings -> Downloads`.

## 10. Wave 14 Full Localization, 1-Click Auto-Detect, and Transfer Polish
- **100% EN / RU PlayStation 5 Localization (`utils/i18n.ts` and all primary screens):**
  - Covers every primary heading, navigation tab, empty state, filter, button, and setting across `TopNavBar`, `HomeView`, `WelcomeHubPanel`, `GameHubSection`, `AllGamesView`, `StoreView`, `StoreGameSheet`, `DownloadsDrawer`, `HostView`, `AddGameModal`, `FriendsModal`, `TrophiesShowcaseModal`, `SettingsModal`, `ControlCenter`, and `PSPromptBar`.
  - Uses authentic PlayStation 5 Russian terminology (`Призы`, `Библиотека игр`, `Загрузки`, `Центр управления`, `Хранилище`, `Хост-студия`, `Портативный бэкап`, `Снимки призов`, `Умный фильтр репаков`, `Режим полного экрана`) with immediate live re-render when switching language in `Settings -> System`.
- **1-Click Auto-Detect Installed Games (`AddGameModal.tsx`, `HostView.tsx`, `api/client.ts`):**
  - Adds a prominent monochrome `Auto-Detect Installed Games` tab in `AddGameModal` plus a direct `Auto-Detect Games` button in `HostView` that opens directly into discovery mode.
  - Queries `auto_discover_pc_game_folders` to list detected titles across local drives (`E:\Games`, Steam, GOG, Epic) with checkboxes, detected `.exe`, size, launcher tag, `Select All`, and batch `Add Selected (N)` import via `add_local_game`.
- **Enhanced Downloads Drawer, Store Sheet, and Background Sync (`DownloadsDrawer.tsx`, `StoreGameSheet.tsx`, `SettingsModal.tsx`):**
  - `DownloadsDrawer` provides a quiet monochrome Cancel/Remove (`X`) button per row backed by `cancel_and_remove_download`, an `Open Folder` action on completed transfers, and a `Sound on Queue Complete` footer toggle (stored in `localStorage`) that plays `playTrophyUnlock()` and displays a localized completion toast when active downloads transition from `> 0` to `0`.
  - `StoreGameSheet` adds a quiet `Copy Magnet` pill next to `Files` on magnet options and an `Open Folder` pill next to `Play` when a game is already installed.
  - `Settings -> System` adds the `Auto-Sync External JSON Sources (every 6h)` toggle bound to `auto_sync_external_sources` in `AppSettings`.

## 11. Wave 15-17 Safe Mod Manager, E2E P2P Friends Chat, Trophy Card Export, and Smart Store Filters
- **Safe Local Mod Manager (`GamePropertiesModal.tsx -> Mods`):**
  - Supports installing `.zip` archives (`Install Mod (.zip)`) or local folders (`Install Mod Folder`) via `pick_mod_file_or_folder` with an inline monochrome confirmation strip for optional mod naming and target subfolder (`mods`, `BepInEx/plugins`, or game root) calling `install_local_mod`.
  - Lists every installed mod (`list_installed_mods`) with version, target subfolder, monochrome enable/disable switch (`set_local_mod_enabled` restoring original backed-up files on disable), and 1-click `Remove` (`uninstall_local_mod` restoring original game files).
  - Displays a clean empty state explaining automatic backup of overwritten files and 1-click rollback.
- **E2E Signed P2P Friends Chat & 1-Click Game Share Cards (`FriendsModal.tsx`, `TopNavBar.tsx`, `ControlCenter.tsx`, `App.tsx`):**
  - Each friend row adds a quiet `Chat` button with a crisp white monochrome unread count pill whenever unread messages exist (`get_unread_chat_counts`, `unread-chat-updated`, and `chat-message-received` events with subtle `playFocusTick()` audio feedback).
  - `TopNavBar` and `ControlCenter` display matching monochrome unread count badges on the Friends button when `unreadChatTotal > 0`.
  - Clicking `Chat` opens an inline monochrome PS5 direct chat pane inside `FriendsModal` (`list_friend_chat_messages`, `mark_friend_chat_read`, `send_friend_chat_message`) with timestamped signed messages (`Delivered` or `Saved locally`), a `Share Game` picker for sending 1-click `ChatGameCardView` payloads, and compact monochrome shared game cards featuring cover art and a 1-click `Connect / Install` action.
- **PS5 Trophy Card PNG Exporter (`TrophiesShowcaseModal.tsx`):**
  - Adds a quiet monochrome `Save Trophy Card (PNG)` pill in the Trophy Level banner that renders a 1200x630 obsidian `#0a0b0e` card on an offscreen `<canvas>` with Peerdeck branding, display name, Trophy Level and progress bar, Platinum/Gold/Silver/Bronze counts with subtle metallic tier accents, and up to 4 top completed titles, triggering a `peerdeck-trophy-card.png` download.
- **ProtonDB Compatibility Badge, Smart Store Filters, and Steam AppID Discovery (`StoreGameSheet.tsx`, `StoreView.tsx`, `AddGameModal.tsx`):**
  - `StoreGameSheet` displays a quiet monochrome `ProtonDB <tier>` indicator alongside Controller Support and Steam Reviews when `protondb_tier` is hydrated.
  - `StoreView` extends `.ps-store-filters` with monochrome Trust scope (`All Sources`, `Verified Swarm`, `External`), Size range (`Any Size`, `Under 5 GB`, `5-25 GB`, `25-60 GB`, `60+ GB`), and a toggleable `Controller` pill wired directly into `search_store_catalog`.
  - `AddGameModal` displays a quiet monochrome `Steam AppID` tag on VDF-discovered Steam games and forwards `steam_app_id` to `add_local_game`.

## 12. Wave 19 Release Tag Intelligence, 30-Day Activity Wrap-Up, Quick Favorites, and Storage Diagnostics
- **Smart Release Tag Parser & Protocol Filter (`StoreGameSheet.tsx`, `utils/format.ts`):**
  - `extractReleaseTags(rawTitle)` extracts up to 3 clean monochrome tags from raw Hydra/Repack/Peerdeck release titles (`vX.Y.Z`, `Build NNNN`, `Repack`, `Portable`, `GOG`, `Online-Fix`, `All DLC`, `Multi`) and renders them inline on each download option row alongside source, size, upload date, protocol, and live seeder count.
  - When a title has at least 3 download options spanning more than one protocol (`peerdeck_swarm`, `magnet`, `http`), renders a compact monochrome protocol filter strip (`All`, `Swarm`, `Magnet`, `Direct` with counts) directly above the download options list while preserving keyboard and gamepad navigation across filtered rows.
- **30-Day Gaming Activity & Streak Summary (`WelcomeHubPanel.tsx`, `TrophiesShowcaseModal.tsx`):**
  - `WelcomeHubPanel` queries `get_gaming_activity_summary(30)` and displays a borderless monochrome activity strip (`X day streak` and 30-day playtime hours) directly under the Welcome heading with zero card bloat; clicking it opens the Trophy and Activity Showcase.
  - `TrophiesShowcaseModal` adds a 4th keyboard and gamepad navigable tab (`Activity` / `Активность`) displaying a PS5 Wrap-Up style 30-day summary: Current Streak, Longest Streak, 30-Day Playtime, Sessions Count, and a clickable Top Played Games bar breakdown that opens each title's trophies and properties view.
- **1-Click Favorite Toggle on Home Screen (`HomeView.tsx`, `App.tsx`):**
  - The Home Screen game action `...` context menu for installed games adds a 1-click `Add to Favorites` / `Remove from Favorites` entry (`onToggleFavoriteGame`) wired through `get_game_properties`, `update_game_properties`, full state refresh, and localized toast confirmation.
- **Peerdeck Storage Diagnostics & Safe Cache Cleanup (`SettingsModal.tsx -> Storage`):**
  - Adds a quiet monochrome `Peerdeck Storage and Cache` section calling `get_storage_diagnostics` to show Saves, Screenshots, Cache and DB, Temp Files, and total Peerdeck data overhead, paired with a 1-click `Clear Temp and Stale Cache` pill calling `clear_peerdeck_temp_cache`, refreshing diagnostics, and notifying the player of freed space.

## 13. Wave 21 Local Torrent Installer, Quick Collections, and Activity Polish
- **1-Click Local `.torrent` Installer with Smart Repack File Picker (`LocalTorrentModal.tsx`, `StoreView.tsx`, `DownloadsDrawer.tsx`, `App.tsx`):**
  - Adds a quiet monochrome `Install .torrent` pill in the `StoreView` connect bar (next to `Import .json File`) and in the `DownloadsDrawer` header.
  - Invokes `pick_torrent_file` and `inspect_local_torrent_file` to open a lazy-loaded obsidian modal featuring an editable game title initialized from `inspect.name`, Total / Selected / Skipped byte telemetry, infohash snippet, a `Smart Filter (Skip extra voices)` toggle pill, `Select All`, and a scrollable file checklist with per-file checkboxes and `Optional` language pack tags.
  - Primary white `Install Selected` button calls `install_local_torrent_file` with `onlyFiles`, refreshes downloads, opens `DownloadsDrawer`, and displays a localized confirmation toast.
- **Drag and Drop Local Hydra JSON Import (`StoreView.tsx`):**
  - Dropping one or more `.json` files anywhere onto `StoreView` displays a frosted monochrome drop overlay and imports each local catalog via `import_local_json_source` with a strict 25 MiB per-file guard.
- **Custom Game Collections Quick-Manager (`HomeView.tsx`, `AllGamesView.tsx`, `App.tsx`):**
  - Installed games in the Home Screen `...` context menu gain a `Collections` submenu listing every existing custom collection with instant checkable membership toggles and an inline `New collection name...` input (press Enter to create and assign immediately via `get_game_properties` and `update_game_properties`).
  - `AllGamesView` adds a subtle `+ New Collection` pill next to the collection filter strip opening an inline monochrome creator with optional installed-game assignment pills, shows member counts on collection tabs, and surfaces each title's collection count cleanly when filtering.
- **Direct Activity Deep-Link & Steam Playtime Import (`WelcomeHubPanel.tsx`, `TrophiesShowcaseModal.tsx`, `AddGameModal.tsx`):**
  - `TrophiesShowcaseModal` accepts `initialTab` (`games`, `platinum`, `recent`, `activity`) so clicking the `WelcomeHubPanel` streak and 30-day playtime strip opens directly on the `Activity` tab.
  - `AddGameModal` Auto-Detect displays imported Steam playtime badges (e.g., `14.3 hrs Steam`) when `playtime_seconds > 0` and forwards `playtime_seconds` into `add_local_game`.
  - Demo mode includes `playtime_seconds: 51_420` on `Balatro` and a 3rd Direct HTTPS mirror option on `Hollow Signal` across `peerdeck_swarm`, `magnet`, and `http` to exercise protocol filtering live.

## 14. Wave 23 Command Palette, Wishlist, Update Alerts, and Official Game Hub News
- **Global PS5 Command Palette (`CommandPaletteModal.tsx`, `TopNavBar.tsx`, `App.tsx`):**
  - Lazy-loaded monochrome obsidian spotlight modal (`max-width: 640px`) opened from anywhere via `Cmd+K` / `Ctrl+K` (including non-Latin layout `KeyK` fallback) or the quiet monochrome shortcut trigger in `TopNavBar`.
  - Live instant filtering across 4 sections: **Games** (installed titles jumping directly to Home focus with an inline quick `Play` pill), **Wishlist** (wishlisted titles opening directly in Store), **Friends** (opening Friends directly), and **Quick Actions** (`Open Store`, `Auto-Detect Installed Games`, `Install .torrent File`, `Trophies and Activity`, `Downloads`, `Settings`, `Toggle Fullscreen`, and `Switch Language (EN / RU)`).
  - Full keyboard (`ArrowUp`, `ArrowDown`, `Enter`, `Escape`) and Gamepad navigation registered via `onRegisterLocalOverlay` so `Escape` and Gamepad Back close only the Command Palette without dismissing underlying views.
- **Persistent Wishlist (`StoreView.tsx`, `StoreGameSheet.tsx`, `App.tsx`, `api/client.ts`):**
  - Backed by `list_wishlist`, `add_to_wishlist`, and `remove_from_wishlist` with Demo Mode pre-seeded for `Solstice Vanguard` and `Cinder Tactics`.
  - `StoreGameSheet` adds a quiet monochrome `Bookmark` pill (`Wishlist` / `Wishlisted`) in the hero action bar with localized toast feedback.
  - `StoreView` adds a quiet monochrome `Wishlist (N)` filter pill alongside the smart filter strip to filter the catalog grid to wishlisted titles across all connected sources.
- **Installed Game Update Available Alerts (`StoreGameSheet.tsx`, `GameHubSection.tsx`, `HomeView.tsx`, `App.tsx`):**
  - Loads update notices via `check_game_updates` on startup and whenever sources or the installed library refresh (Demo Mode pre-seeded with `Starlight Foundry v1.5.0 Build 20261220` from `Libre Arcade Guild`).
  - Displays a quiet monochrome `Update Available` banner inside `StoreGameSheet` and inside the expanded `GameHubSection` Overview with newest release title, source, upload date, and a `View in Store` action jumping straight to the title in Store.
- **Official News and Patch Notes (`GameHubSection.tsx`, `api/client.ts`):**
  - Fetches `get_game_news` when a title's Game Hub expands and renders a horizontal monochrome **Official News and Patch Notes** card row integrated into 2D keyboard and gamepad navigation (feed label, relative date, title, and cleaned plain-text snippet).
  - Selecting any news card opens a monochrome inline article reader modal registered with `onRegisterLocalOverlay` (`Escape` and Gamepad Back dismiss only the reader) displaying full formatted paragraphs and a verified HTTPS `Read Full Post` external link (`rel="noopener noreferrer"`).
