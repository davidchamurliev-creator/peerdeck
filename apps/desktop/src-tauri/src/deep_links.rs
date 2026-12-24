use serde::{Deserialize, Serialize};

const MAX_CONNECT_NODE_ID_CHARS: usize = 256;
const MAX_SOURCE_URL_BYTES: usize = 4096;
const MAX_MAGNET_URI_BYTES: usize = 8192;
const MAX_FILE_PATH_BYTES: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeepLinkPayloadView {
    pub kind: String,
    pub value: String,
    pub raw: String,
}

fn decode_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn percent_decode_utf8(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("truncated percent encoding".to_string());
            }
            let hi = decode_hex_nibble(bytes[i + 1])
                .ok_or_else(|| "invalid hex digit in percent encoding".to_string())?;
            let lo = decode_hex_nibble(bytes[i + 2])
                .ok_or_else(|| "invalid hex digit in percent encoding".to_string())?;
            let decoded = (hi << 4) | lo;
            if decoded == 0 {
                return Err("nul byte is not allowed in deep link".to_string());
            }
            out.push(decoded);
            i += 3;
        } else {
            if bytes[i] == 0 {
                return Err("nul byte is not allowed in deep link".to_string());
            }
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "percent-decoded payload is not valid UTF-8".to_string())
}

fn strip_ascii_prefix_ci<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let head = input.as_bytes().get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix.as_bytes()) {
        input.get(prefix.len()..)
    } else {
        None
    }
}

fn has_non_file_uri_scheme(raw: &str) -> bool {
    let Some(colon_idx) = raw.find(':') else {
        return false;
    };
    if colon_idx <= 1 {
        return false;
    }
    let scheme = &raw[..colon_idx];
    let rest = &raw[colon_idx + 1..];
    if !rest.starts_with("//") {
        return false;
    }
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return false;
    }
    !scheme.eq_ignore_ascii_case("file")
}

fn normalize_file_uri_to_path(raw: &str) -> Result<String, String> {
    let without_scheme = strip_ascii_prefix_ci(raw, "file://")
        .ok_or_else(|| "not a file URI".to_string())?;
    let stripped_host = if let Some(after_local) = strip_ascii_prefix_ci(without_scheme, "localhost/")
    {
        format!("/{after_local}")
    } else {
        without_scheme.to_string()
    };
    let path_without_query = stripped_host
        .split(['?', '#'])
        .next()
        .unwrap_or(&stripped_host);
    let decoded = percent_decode_utf8(path_without_query)?;
    let bytes = decoded.as_bytes();
    if bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        Ok(decoded[1..].to_string())
    } else {
        Ok(decoded)
    }
}

fn has_valid_filename_with_ext(path: &str, ext_with_dot: &str) -> bool {
    if path.len() <= ext_with_dot.len() || path.len() > MAX_FILE_PATH_BYTES {
        return false;
    }
    let tail_start = path.len() - ext_with_dot.len();
    if !path.is_char_boundary(tail_start) {
        return false;
    }
    if !path[tail_start..].eq_ignore_ascii_case(ext_with_dot) {
        return false;
    }
    let file_name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .trim();
    file_name.len() > ext_with_dot.len()
}

pub fn parse_deep_link_arg(raw: &str) -> Option<DeepLinkPayloadView> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(|ch| ch.is_control())
    {
        return None;
    }

    if let Some(rest) = strip_ascii_prefix_ci(trimmed, "peerdeck://") {
        if let Some(node_part) = strip_ascii_prefix_ci(rest, "connect/") {
            let without_query = node_part.split(['?', '#']).next().unwrap_or(node_part);
            let candidate = without_query.trim_end_matches('/').trim();
            let decoded = percent_decode_utf8(candidate).ok()?;
            let clean = decoded.trim();
            if clean.is_empty()
                || clean.chars().count() > MAX_CONNECT_NODE_ID_CHARS
                || clean.chars().any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '\\')
            {
                return None;
            }
            return Some(DeepLinkPayloadView {
                kind: "connect_peer".to_string(),
                value: clean.to_string(),
                raw: trimmed.to_string(),
            });
        }

        if let Some(encoded_source) = strip_ascii_prefix_ci(rest, "source/") {
            let decoded = percent_decode_utf8(encoded_source).ok()?;
            let clean = decoded.trim();
            if clean.is_empty()
                || clean.len() > MAX_SOURCE_URL_BYTES
                || clean.chars().any(|c| c.is_control())
            {
                return None;
            }
            let allowed = if let Some(after) = strip_ascii_prefix_ci(clean, "https://") {
                !after.is_empty()
            } else if let Some(after) = strip_ascii_prefix_ci(clean, "http://") {
                !after.is_empty()
            } else if let Some(after) = strip_ascii_prefix_ci(clean, "iroh:") {
                !after.trim().is_empty()
            } else {
                false
            };
            if !allowed {
                return None;
            }
            return Some(DeepLinkPayloadView {
                kind: "add_source".to_string(),
                value: clean.to_string(),
                raw: trimmed.to_string(),
            });
        }

        return None;
    }

    if strip_ascii_prefix_ci(trimmed, "hydralauncher://").is_some()
        || strip_ascii_prefix_ci(trimmed, "hydra://").is_some()
    {
        let extracted = crate::external_sources::normalize_external_source_urls(trimmed);
        let first = extracted.into_iter().next()?;
        let clean = first.trim();
        if clean.is_empty()
            || clean.len() > MAX_SOURCE_URL_BYTES
            || clean.chars().any(|c| c.is_control())
        {
            return None;
        }
        let allowed = if let Some(after) = strip_ascii_prefix_ci(clean, "https://") {
            !after.is_empty()
        } else if let Some(after) = strip_ascii_prefix_ci(clean, "http://") {
            !after.is_empty()
        } else {
            false
        };
        if !allowed {
            return None;
        }
        return Some(DeepLinkPayloadView {
            kind: "add_source".to_string(),
            value: clean.to_string(),
            raw: trimmed.to_string(),
        });
    }

    if let Some(magnet_query) = strip_ascii_prefix_ci(trimmed, "magnet:?") {
        if magnet_query.trim().is_empty() || trimmed.len() > MAX_MAGNET_URI_BYTES {
            return None;
        }
        return Some(DeepLinkPayloadView {
            kind: "magnet".to_string(),
            value: trimmed.to_string(),
            raw: trimmed.to_string(),
        });
    }

    if has_non_file_uri_scheme(trimmed) {
        return None;
    }

    let resolved_path = if strip_ascii_prefix_ci(trimmed, "file://").is_some() {
        normalize_file_uri_to_path(trimmed).ok()?
    } else {
        trimmed.to_string()
    };

    if resolved_path.chars().any(|c| c.is_control()) {
        return None;
    }

    if has_valid_filename_with_ext(&resolved_path, ".torrent") {
        return Some(DeepLinkPayloadView {
            kind: "torrent_file".to_string(),
            value: resolved_path,
            raw: trimmed.to_string(),
        });
    }

    if has_valid_filename_with_ext(&resolved_path, ".json") {
        return Some(DeepLinkPayloadView {
            kind: "json_source".to_string(),
            value: resolved_path,
            raw: trimmed.to_string(),
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decode_utf8_handles_ascii_utf8_and_rejects_malformed() {
        assert_eq!(
            percent_decode_utf8("https%3A%2F%2Fexample.com%2Fmy%20catalog.json").unwrap(),
            "https://example.com/my catalog.json"
        );
        assert_eq!(
            percent_decode_utf8("%D0%9F%D1%80%D0%B8%D0%B2%D0%B5%D1%82").unwrap(),
            "Привет"
        );
        assert!(percent_decode_utf8("bad%2").is_err());
        assert!(percent_decode_utf8("bad%ZZ").is_err());
        assert!(percent_decode_utf8("nul%00byte").is_err());
        assert!(percent_decode_utf8("%FF%FE").is_err());
    }

    #[test]
    fn parses_connect_peer_and_validates_bounds() {
        let parsed = parse_deep_link_arg("peerdeck://connect/abc123nodeid").unwrap();
        assert_eq!(parsed.kind, "connect_peer");
        assert_eq!(parsed.value, "abc123nodeid");
        assert_eq!(parsed.raw, "peerdeck://connect/abc123nodeid");

        let trailing_slash = parse_deep_link_arg("PEERDECK://connect/peer-42/").unwrap();
        assert_eq!(trailing_slash.kind, "connect_peer");
        assert_eq!(trailing_slash.value, "peer-42");

        assert!(parse_deep_link_arg("peerdeck://connect/").is_none());
        assert!(parse_deep_link_arg("peerdeck://connect/a/b").is_none());
        let too_long = format!("peerdeck://connect/{}", "a".repeat(257));
        assert!(parse_deep_link_arg(&too_long).is_none());
        let max_ok = format!("peerdeck://connect/{}", "a".repeat(256));
        assert_eq!(
            parse_deep_link_arg(&max_ok).unwrap().value.len(),
            256
        );
    }

    #[test]
    fn parses_add_source_and_rejects_disallowed_schemes() {
        let https_res = parse_deep_link_arg(
            "peerdeck://source/https%3A%2F%2Fcdn.example.org%2Fsources%2Fgames.json",
        )
        .unwrap();
        assert_eq!(https_res.kind, "add_source");
        assert_eq!(https_res.value, "https://cdn.example.org/sources/games.json");

        let http_res = parse_deep_link_arg(
            "peerdeck://source/http%3A%2F%2F192.168.1.20%3A8080%2Fsource.json",
        )
        .unwrap();
        assert_eq!(http_res.kind, "add_source");
        assert_eq!(http_res.value, "http://192.168.1.20:8080/source.json");

        let iroh_res = parse_deep_link_arg("peerdeck://source/iroh%3Anode9988").unwrap();
        assert_eq!(iroh_res.kind, "add_source");
        assert_eq!(iroh_res.value, "iroh:node9988");

        assert!(parse_deep_link_arg("peerdeck://source/javascript%3Aalert(1)").is_none());
        assert!(parse_deep_link_arg("peerdeck://source/file%3A%2F%2F%2Fetc%2Fpasswd").is_none());
        assert!(parse_deep_link_arg("peerdeck://source/ftp%3A%2F%2Fexample.com%2Fa.json").is_none());
        assert!(parse_deep_link_arg("peerdeck://source/https%3A%2F%2F").is_none());
        assert!(parse_deep_link_arg("peerdeck://source/iroh%3A").is_none());
        assert!(parse_deep_link_arg("peerdeck://source/%ZZ").is_none());
        assert!(parse_deep_link_arg("peerdeck://unknown/abc").is_none());

        let hydra_res = parse_deep_link_arg(
            "hydralauncher://install-source?urls=https%3A%2F%2Fhydralinks.cloud%2Fsources%2Ffitgirl.json",
        )
        .unwrap();
        assert_eq!(hydra_res.kind, "add_source");
        assert_eq!(
            hydra_res.value,
            "https://hydralinks.cloud/sources/fitgirl.json"
        );

        let hydra_short = parse_deep_link_arg(
            "hydra://install-source?url=https%3A%2F%2Fgithub.com%2Ffoo%2Fbar%2Fblob%2Fmain%2Flist.json",
        )
        .unwrap();
        assert_eq!(hydra_short.kind, "add_source");
        assert_eq!(
            hydra_short.value,
            "https://raw.githubusercontent.com/foo/bar/main/list.json"
        );

        assert!(
            parse_deep_link_arg("hydralauncher://install-source?urls=javascript%3Aalert(1)")
                .is_none()
        );
        assert!(parse_deep_link_arg("hydralauncher://install-source").is_none());
    }

    #[test]
    fn parses_magnet_uris_within_size_limit() {
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Hollow+Knight";
        let parsed = parse_deep_link_arg(magnet).unwrap();
        assert_eq!(parsed.kind, "magnet");
        assert_eq!(parsed.value, magnet);

        assert!(parse_deep_link_arg("magnet:?").is_none());
        let oversized = format!("magnet:?xt=urn:btih:{}", "a".repeat(9000));
        assert!(parse_deep_link_arg(&oversized).is_none());
    }

    #[test]
    fn parses_torrent_and_json_file_paths_and_file_uris() {
        let unix_torrent = parse_deep_link_arg("/Users/gamer/Downloads/celeste.torrent").unwrap();
        assert_eq!(unix_torrent.kind, "torrent_file");
        assert_eq!(unix_torrent.value, "/Users/gamer/Downloads/celeste.torrent");

        let uri_torrent =
            parse_deep_link_arg("file:///Users/gamer/My%20Games/Hades%20II.TORRENT").unwrap();
        assert_eq!(uri_torrent.kind, "torrent_file");
        assert_eq!(uri_torrent.value, "/Users/gamer/My Games/Hades II.TORRENT");

        let win_uri_torrent =
            parse_deep_link_arg("file:///C:/Downloads/test%20pack.torrent").unwrap();
        assert_eq!(win_uri_torrent.kind, "torrent_file");
        assert_eq!(win_uri_torrent.value, "C:/Downloads/test pack.torrent");

        let win_path = parse_deep_link_arg(r"C:\Users\gamer\sources.json").unwrap();
        assert_eq!(win_path.kind, "json_source");
        assert_eq!(win_path.value, r"C:\Users\gamer\sources.json");

        let uri_json = parse_deep_link_arg("file://localhost/tmp/catalog.json").unwrap();
        assert_eq!(uri_json.kind, "json_source");
        assert_eq!(uri_json.value, "/tmp/catalog.json");

        assert!(parse_deep_link_arg("https://example.com/catalog.json").is_none());
        assert!(parse_deep_link_arg("http://example.com/file.torrent").is_none());
        assert!(parse_deep_link_arg(".torrent").is_none());
        assert!(parse_deep_link_arg("/tmp/.json").is_none());
    }

    #[test]
    fn ignores_flags_and_unrelated_arguments() {
        assert!(parse_deep_link_arg("").is_none());
        assert!(parse_deep_link_arg("   ").is_none());
        assert!(parse_deep_link_arg("--minimized").is_none());
        assert!(parse_deep_link_arg("-v").is_none());
        assert!(parse_deep_link_arg("/Applications/Peerdeck.app").is_none());
        assert!(parse_deep_link_arg("/Users/gamer/notes.txt").is_none());
        assert!(parse_deep_link_arg("magnet:?xt=urn:btih:abc\nnewline").is_none());
        assert!(parse_deep_link_arg("Привет мир! файл.txt").is_none());

        let cyrillic_torrent = parse_deep_link_arg("Привет мир!.torrent").unwrap();
        assert_eq!(cyrillic_torrent.kind, "torrent_file");
        assert_eq!(cyrillic_torrent.value, "Привет мир!.torrent");

        let cjk_json = parse_deep_link_arg("ゲームコレクション.json").unwrap();
        assert_eq!(cjk_json.kind, "json_source");
        assert_eq!(cjk_json.value, "ゲームコレクション.json");
    }
}
