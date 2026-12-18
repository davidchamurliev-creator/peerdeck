# Peerdeck UI Design Specification (1-to-1 PlayStation 5 OS, Zero AI-Slop)

## 1. Hard Anti-Neurodesign Bans (Automatic Rejection)
- BANNED colors: no Tailwind indigo (`#6366f1`, `#4f46e5`), no neon cyan (`#38bdf8`, `#06b6d4`), no purple-to-blue gradients, no colored glowing box-shadows.
- BANNED clutter: no card-inside-card boxes, no bordered badge soup, no colored left-edge accent strips, no status dots on every list item, no decorative emojis.
- BANNED home screen metadata: NEVER show file size (`4.28 GB`), install path (`E:\Games\...`), platform strings (`windows-x64`), license tags, quorum numbers (`1/1`), or technical network strings (`LAN Direct`, `iroh:...`) on the Home Screen.
- BANNED home screen host controls: NEVER show `Add Game`, `Scan Folder`, or `Share This PC` buttons on the `Games` Home Screen. Those belong exclusively inside the `Host` tab.
- BANNED punctuation: zero middle dots, zero em-dashes, zero en-dashes.

## 2. Authentic PlayStation 5 Color & Typography System
- Canvas: pure deep obsidian `#0a0b0e`.
- Backdrop scrim: clean neutral dark directional gradient (`linear-gradient(90deg, rgba(10,11,14,0.88) 0%, rgba(10,11,14,0.45) 48%, rgba(10,11,14,0.12) 100%)` combined with bottom vignette `linear-gradient(0deg, rgba(10,11,14,0.92) 0%, rgba(10,11,14,0.2) 55%, rgba(10,11,14,0.35) 100%)`).
- Text hierarchy: primary `#f5f6f8`, secondary `rgba(255,255,255,0.62)`, muted `rgba(255,255,255,0.38)`.
- Focus ring: crisp pure white `2.5px solid #ffffff` with `3px` outline-offset and subtle dark shadow (`0 12px 32px rgba(0,0,0,0.55)`).
- Primary CTA pill: pure white `#ffffff` background, `#0a0b0e` text, `999px` radius, subtle scale `1.02` on hover.
- Secondary icon buttons: `48px` circle, `rgba(255,255,255,0.12)` background, `backdrop-filter: blur(20px)`, brightens to `rgba(255,255,255,0.22)` on hover, zero colored borders.
- Typography: system humanist sans (`-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif`). Use Light (`300`) weight for large titles and clock, Regular (`400`) for subtitles, Medium (`500`) for CTA buttons and active tabs.

## 3. Exact 1-to-1 PlayStation 5 Home Screen Anatomy (`Games` View)
- Viewport: `100vh`, `overflow: hidden`, generous safe padding (`56px` left/right, `28px` top, `56px` bottom).
- Top Bar (`56px`):
  - Left: only 2 quiet tabs (`Games`, `Host`). Active tab `#ffffff` weight `500`, inactive `rgba(255,255,255,0.5)` weight `300`.
  - Right: minimal monochrome icons with zero boxes/borders: Search, Downloads (tiny crisp white dot only when active or update ready), Friends, Settings, and light-weight clock (`12:55`).
- Upper-Left Tile Rail (horizontal scrollable strip with smooth snap):
  - Tile 0 (ALWAYS leftmost): **Store** tile (`104px` square idle, `136px` focused, `16px` radius, clean matte `#16181f` surface with crisp white shopping bag icon and quiet label below only when focused).
  - Tiles 1..N: Unified game tiles (installed games first, then games from connected sources, deduplicated by `(source_id, game_id)`). Clean square `104px -> 136px` rounded (`16px`) artwork tiles with ZERO text/badges stamped over artwork (only a tiny subtle translucent download-arrow icon in bottom-right corner if not yet installed, or thin white bottom progress line if downloading).
  - Final Tile (far right): **Game Library** tile (4-square grid icon) opening full collection/filter grid.
- Lower-Left Hero Anchor (minimal, calm, zero clutter):
  - When **Store tile** is focused:
    - Heading: `Store`
    - If 0 sources connected: single clean inline bar (`Paste a link or friend code...`) + white pill **`Connect`**. One paste and Enter immediately fills the Home rail with games!
    - If 1+ sources connected: short quiet line (`N games ready from M sources`) + white pill **`Open Store`** + round **`+`** button to quickly paste another link.
  - When a **Game tile** is focused:
    - Heading: Game Title (`44px`, weight `300`, tight tracking).
    - Action Row (ONLY 2 controls):
      1. Primary white pill: **`Play`** (if installed), **`Download`** (if from Store and not installed; starts immediately if 1 drive, or opens minimal Drive Picker if 2+ drives), **`Downloading 42%`** (with clean white fill progress bar), or muted red **`Unavailable`** (if revoked).
      2. Single circular **`More`** button (`MoreHorizontal` icon) opening a clean PS5 floating menu with secondary actions (`Properties`, `Saves`, `Trophies`, `Screenshots`, `Notes`, `Mods`, `Storage / Move`, `Verify Files`, `Trust Info`, `Uninstall`).
  - When **Game Library tile** is focused:
    - Heading: `Game Library` + white pill **`Open Library`**.

## 4. User-Lazy Flows
- **Consumer Flow (1 paste -> Play):** Open app -> focus is on `Store` tile (if empty) -> paste ONE link or `iroh:...` code -> hit Enter -> all games appear right in the PS5 Home rail -> select any game -> click **`Download`** -> click **`Play`**.
- **Host Flow (`Host` top tab only):** Clean separated studio screen with Share Code (`iroh:...`) 1-click copy, `+ Add Game`, `Scan Folder`, shared games management (artwork/unshare), and active upload peers.
- **Settings (`Settings` gear):** Clean PS5-style left-menu + right-panel overlay housing `Storage` (multi-drive manager), `Downloads`, `Updates`, `System` (autostart, tray unload, SteamGridDB key).
