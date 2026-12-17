# OpenDepot Flagship Source Template

Production template for hosting a cryptographically signed OpenDepot Source on GitHub Pages at zero hosting cost, with optional BitTorrent DHT (BEP 44) discovery.

## Overview (English)

An OpenDepot Source is a static repository of game manifests, `.torrent` metadata files, a root-signed `source.json` trust anchor, a signed `revocations.json` list, and a compressed signed `catalog.json.zst` index. Every release requires M-of-N Ed25519 curator attestations before clients trust or install it.

### Repository Layout

```text
source.json
revocations.json
catalog.json
catalog.json.zst
manifests/
  <game_id>/
    <version>.json
torrents/
  <game_id>-<version>-<platform>.torrent
examples/
  manifest-template.json
.github/
  workflows/
    publish-source.yml
```

### Quickstart

1. Fork or clone this template repository and enable GitHub Pages (Source: GitHub Actions) in repository settings.
2. Generate offline root, curator, and optional DHT keys (keep `.key.json` files private and never commit them):

```bash
mkdir -p keys
opendepot keygen --id root-2026 --role root --out keys/root
opendepot keygen --id curator-alice --role curator --out keys/curator-alice
opendepot keygen --id curator-bob --role curator --out keys/curator-bob
opendepot keygen --id dht-main --role dht --out keys/dht-main
```

3. Initialize `source.json` and `revocations.json` with a 2-of-2 curator quorum:

```bash
opendepot source init \
  --dir . \
  --id org.example.flagship \
  --name "Example Open Source Games" \
  --description "Curated open-source and DRM-free releases" \
  --quorum 2 \
  --root-key keys/root.key.json \
  --curator-keys keys/curator-alice.pub.json,keys/curator-bob.pub.json \
  --mirror https://<owner>.github.io/<repo> \
  --dht-key keys/dht-main.pub.json
```

4. Pack a game directory into a `.torrent` file and an unsigned manifest:

```bash
opendepot pack \
  --input ./staging/openttd-14.1 \
  --out-source . \
  --game-id openttd \
  --title "OpenTTD" \
  --version 14.1 \
  --platform linux-x86_64 \
  --executable openttd \
  --summary "Open-source transport simulation game" \
  --genres Simulation,Strategy \
  --license GPL-2.0-only
```

5. Collect M-of-N curator attestations from independent curators after reviewing files and hashes:

```bash
opendepot sign \
  --manifest manifests/openttd/14.1.json \
  --curator-key keys/curator-alice.key.json \
  --tool sha256-audit \
  --notes "Verified upstream tarball and binary hashes"

opendepot sign \
  --manifest manifests/openttd/14.1.json \
  --curator-key keys/curator-bob.key.json \
  --tool clamav \
  --notes "Clean scan and smoke test passed"
```

6. Build the signed catalog and P2P catalog bundle torrent:

```bash
opendepot catalog build \
  --source-dir . \
  --curator-key keys/curator-alice.key.json \
  --out-bundle-torrent torrents/catalog-bundle.torrent
```

7. Audit the entire source locally before opening a pull request or pushing to `main`:

```bash
opendepot verify --source-dir .
```

8. Optional: publish the catalog bundle pointer to BitTorrent DHT (BEP 44):

```bash
opendepot publish-dht \
  --source-dir . \
  --dht-key keys/dht-main.key.json \
  --bundle-infohash <infohash_v1_from_catalog_build>
```

9. Emergency revocation of a compromised or broken release:

```bash
opendepot revoke \
  --source-dir . \
  --game-id openttd \
  --version 14.1 \
  --platform linux-x86_64 \
  --reason "Upstream security advisory" \
  --curator-key keys/curator-alice.key.json
```

### GitHub Actions Automation

- Pull requests targeting `main` run `opendepot verify --source-dir .` to reject invalid signatures, missing quorum, unsafe paths, or corrupted hashes.
- Pushes to `main` verify the source, optionally rebuild `catalog.json.zst` and `catalog-bundle.torrent` if `CURATOR_KEY_JSON` is configured as a repository secret, optionally announce to DHT if `DHT_KEY_JSON` is configured, and deploy static artifacts to GitHub Pages.
- Set repository variable `OPENDEPOT_CLI_URL` to a prebuilt `opendepot` Linux x86_64 binary URL, or `OPENDEPOT_REPO` to a Git repository URL if you prefer compiling `opendepot-cli` in CI.

---

## Быстрый старт (Русский)

OpenDepot Source представляет собой статический репозиторий с манифестами игр, файлами `.torrent`, корневым документом доверия `source.json`, списком отзывов `revocations.json` и сжатым подписанным каталогом `catalog.json.zst`. Каждый релиз требует подписей M из N кураторов (Ed25519), прежде чем клиент признает его доверенным.

### Пошаговый запуск на GitHub Pages за $0

1. Сделайте форк этого шаблона и включите GitHub Pages в настройках репозитория (источник: GitHub Actions).
2. Сгенерируйте корневой ключ, ключи кураторов и при необходимости ключ DHT. Приватные файлы `*.key.json` храните локально и не загружайте в репозиторий:

```bash
mkdir -p keys
opendepot keygen --id root-2026 --role root --out keys/root
opendepot keygen --id curator-alice --role curator --out keys/curator-alice
opendepot keygen --id curator-bob --role curator --out keys/curator-bob
opendepot keygen --id dht-main --role dht --out keys/dht-main
```

3. Инициализируйте источник (`source.json` и `revocations.json`) с кворумом 2 из 2:

```bash
opendepot source init \
  --dir . \
  --id org.example.flagship \
  --name "Example Open Source Games" \
  --description "Подборка open-source и DRM-free игр" \
  --quorum 2 \
  --root-key keys/root.key.json \
  --curator-keys keys/curator-alice.pub.json,keys/curator-bob.pub.json \
  --mirror https://<owner>.github.io/<repo> \
  --dht-key keys/dht-main.pub.json
```

4. Упакуйте директорию с игрой в `.torrent` и неподписанный манифест:

```bash
opendepot pack \
  --input ./staging/openttd-14.1 \
  --out-source . \
  --game-id openttd \
  --title "OpenTTD" \
  --version 14.1 \
  --platform linux-x86_64 \
  --executable openttd \
  --summary "Свободный транспортный симулятор" \
  --genres Simulation,Strategy \
  --license GPL-2.0-only
```

5. Соберите подписи кураторов (M из N) после проверки файлов и контрольных сумм:

```bash
opendepot sign --manifest manifests/openttd/14.1.json --curator-key keys/curator-alice.key.json --tool sha256-audit
opendepot sign --manifest manifests/openttd/14.1.json --curator-key keys/curator-bob.key.json --tool clamav
```

6. Соберите подписанный каталог `catalog.json.zst` и торрент-бандл каталога:

```bash
opendepot catalog build \
  --source-dir . \
  --curator-key keys/curator-alice.key.json \
  --out-bundle-torrent torrents/catalog-bundle.torrent
```

7. Проверьте весь источник локально и при необходимости опубликуйте указатель в BitTorrent DHT (BEP 44):

```bash
opendepot verify --source-dir .
opendepot publish-dht --source-dir . --dht-key keys/dht-main.key.json --bundle-infohash <infohash_v1>
```

8. Отправьте изменения в ветку `main`: workflow `.github/workflows/publish-source.yml` проверит подписи и опубликует статический источник на GitHub Pages.
