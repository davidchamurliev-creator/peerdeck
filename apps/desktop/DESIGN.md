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
- Translucent matte surfaces: `rgba(20, 22, 28, 0.64)` to `rgba(20, 22, 28, 0.72)` with `backdrop-filter: blur(24px)` and subtle `1px solid rgba(255,255,255,0.08)` hairlines.
- Text hierarchy: primary `#f5f6f8`, secondary `rgba(255,255,255,0.62)`, muted `rgba(255,255,255,0.38)`.
- Focus ring: crisp pure white `2.5px solid #ffffff` (or `2px solid #ffffff` on hub cards) with `3px` outline-offset and subtle dark shadow (`0 12px 32px rgba(0,0,0,0.55)`).
- Primary CTA pill: pure white `#ffffff` background, `#0a0b0e` text, `999px` radius, subtle scale `1.02` on hover.
- Secondary icon buttons: `48px` circle, `rgba(255,255,255,0.12)` background, `backdrop-filter: blur(20px)`, brightens to `rgba(255,255,255,0.22)` on hover, zero colored borders.
- Typography: system humanist sans (`-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif`). Use Light (`300`) weight for large titles, widget figures, and clock, Regular (`400`) for subtitles and section headers, Medium (`500`) for CTA buttons and active tabs.

## 3. Exact 1-to-1 PlayStation 5 Home Screen Anatomy (`Games` View)
- Viewport: `100vh`, `overflow: hidden`, generous safe padding (`56px` left/right, `28px` top, `56px` bottom).
- Top Bar (`56px`):
  - Left: only 2 quiet tabs (`Games`, `Host`). Active tab `#ffffff` weight `500`, inactive `rgba(255,255,255,0.5)` weight `300`.
  - Right: minimal monochrome icons with zero boxes/borders: Search, Downloads (tiny crisp white dot only when active or update ready), Friends, Settings, and light-weight clock (`12:55`).
- Upper-Left Tile Rail (horizontal scrollable strip with smooth snap):
  - Tile 0 (ALWAYS far left): **Store** tile (`104px` square idle, `136px` focused, `16px` radius, clean matte `#16181f` surface with crisp white shopping bag icon and quiet label below only when focused).
  - Tile 1: **Welcome Hub** tile (clean minimal monochrome hub icon inside `.ps-tile-system`, caption `Welcome` when focused). Default initial focus whenever at least 1 source or game exists; falls back to `Store` only when completely empty.
  - Tiles 2..N: Unified game tiles deduplicated by `(source_id, game_id)` and strictly sorted:
    1. Installed games with `last_played_at` descending (most recently played sits immediately at index 2, right next to Welcome Hub; launching any game immediately promotes it to index 2).
    2. Installed games without `last_played_at`, alphabetical by title.
    3. Uninstalled catalog games from connected sources, alphabetical by title.
    Clean square `104px -> 136px` rounded (`16px`) artwork tiles with ZERO text/badges stamped over artwork (only a tiny subtle translucent download-arrow icon in bottom-right corner if not yet installed, or thin white bottom progress line if downloading).
  - Final Tile (far right): **Game Library** tile (4-square grid icon) opening full collection/filter grid.
- Lower-Left Hero Anchor (minimal, calm, zero clutter):
  - When **Store tile** is focused:
    - Heading: `Store`
    - If 0 sources connected: single clean inline bar (`Paste a link or friend code...`) + white pill **`Connect`**. One paste and Enter immediately fills the Home rail with games.
    - If 1+ sources connected: short quiet line (`N games ready from M sources`) + white pill **`Open Store`** + round **`+`** button to quickly paste another link.
  - When **Welcome Hub tile** is focused:
    - Calm customizable PS5 Welcome Hub widget grid directly beneath the rail with generous whitespace and translucent matte cards (`rgba(20, 22, 28, 0.64)`, `backdrop-filter: blur(24px)`).
    - Top-right unobtrusive **`Edit Widgets`** pill toggles widget visibility, left/right order, and Welcome Hub backdrop (`Obsidian`, `Latest Game Art`, `Minimal Mist`), persisted to `localStorage`.
    - 7 toggleable widgets: Storage, Friends Online, Trophies, Downloads and Network, Media Gallery, Controller and System, Quick Store and Sources.
  - When a **Game tile** is focused (above the fold):
    - Heading: Game Title (`44px`, weight `300`, tight tracking).
    - Action Row (ONLY 2 controls):
      1. Primary white pill: **`Play`** (if installed), **`Download`** (if from Store and not installed; starts immediately if 1 drive, or opens minimal Drive Picker if 2+ drives), **`Downloading 42%`** (with clean white fill progress bar), or muted red **`Unavailable`** (if revoked).
      2. Single circular **`More`** button (`MoreHorizontal` icon) opening a clean PS5 floating menu with secondary actions (`Properties`, `Saves`, `Trophies`, `Screenshots`, `Notes`, `Mods`, `Storage and Move`, `Verify Files`, `Trust and Security`, `Uninstall`).
    - Subtle bottom peek strip (`~36px` preview of Game Hub cards + quiet downward chevron hint) invites scrolling down without adding clutter above the fold.
  - When **Game Library tile** is focused:
    - Heading: `Game Library` + white pill **`Open Library`**.

## 4. Authentic PlayStation 5 Game Hub Vertical Scroll-Down
- Triggered on any focused Game tile via `ArrowDown`, Gamepad D-pad Down, mouse wheel down, or clicking the bottom peek strip.
- Exited back to the Home rail via `ArrowUp` at top of scroll, `Escape`, Gamepad Back (`O`/`B`), mouse wheel up at top, or clicking the compact header Back button.
- Top Home tile rail slides and fades out smoothly; a compact sticky top-left game header appears (`44px` rounded square cover icon + clean medium game title on the left, compact Play/Download pill + More circle + Back hint on the right).
- Full-bleed game artwork remains clearly visible behind the entire scrolled Game Hub using a gentle directional translucent scrim rather than solid opaque black blocks.
- 6 clean horizontal card rows with quiet section headers, crisp pure white `2px solid #ffffff` hover/focus rings, and translucent dark bottom caption strips:
  1. **Overview and Playtime**: Playtime, Last Played, Version and Status, Cloud P2P Saves with 1-click sync.
  2. **Trophies**: Completion summary card and horizontal trophy cards with subtle metallic tier icons.
  3. **Screenshots**: 16:9 media cards with translucent dark bottom caption bars and fullscreen lightbox preview.
  4. **Mods and Add-ons**: Square add-on cards with name, version, and clean enable/disable switch.
  5. **Friends**: Friends or Circle members playing this title or currently online.
  6. **Notes and Verification**: Pinned game note preview and curator trust / file verification actions.

## 5. User-Lazy Flows
- **Consumer Flow (1 paste -> Play):** Open app -> focus starts on `Welcome` (or `Store` if completely empty) -> paste ONE link or `iroh:...` code -> hit Enter -> all games appear right in the PS5 Home rail -> select any game -> click **`Download`** -> click **`Play`**.
- **Host Flow (`Host` top tab only):** Clean separated studio screen with Share Code (`iroh:...`) 1-click copy, `+ Add Game`, `Scan Folder`, shared games management (artwork/unshare), and active upload peers.
- **Settings (`Settings` gear):** Clean PS5-style left-menu + right-panel overlay housing `Storage` (multi-drive manager), `Downloads`, `Updates`, `System` (autostart, tray unload, SteamGridDB key).
