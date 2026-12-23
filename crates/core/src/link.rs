//! Recognising and checking magnet links and .torrent files.
//!
//! These checks run on both ends. The receiver must never hand the operating
//! system something that is not a magnet link or a real torrent file, whatever
//! the other side sends.

use anyhow::{bail, ensure, Context, Result};
use std::path::{Path, PathBuf};

pub const MAX_TORRENT_BYTES: usize = 32 * 1024 * 1024;
const MAX_MAGNET_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Magnet { uri: String, name: String },
    Torrent { bytes: Vec<u8>, name: String },
}

impl Link {
    /// Accepts what an operating system passes to a default app: a magnet
    /// link, a file path, or a file:// URL.
    pub fn from_os_argument(arg: &str) -> Result<Link> {
        let arg = arg.trim();
        if starts_with_ignore_case(arg, "magnet:") {
            return Link::magnet(arg);
        }
        Link::torrent_file(&file_from_os_argument(arg)?)
    }

    pub fn magnet(uri: &str) -> Result<Link> {
        let uri = escape_unsafe(uri.trim());
        check_magnet(&uri)?;
        let name = magnet_name(&uri);
        Ok(Link::Magnet { uri, name })
    }

    pub fn torrent_file(path: &Path) -> Result<Link> {
        let shown = path.display();
        let size = std::fs::metadata(path).with_context(|| format!("Can't read {shown}"))?.len();
        ensure!(size <= MAX_TORRENT_BYTES as u64, "{shown} is too large to be a torrent file");
        let bytes = std::fs::read(path).with_context(|| format!("Can't read {shown}"))?;
        Link::torrent(bytes).with_context(|| format!("{shown} is not a valid torrent file"))
    }

    pub fn torrent(bytes: Vec<u8>) -> Result<Link> {
        ensure!(bytes.len() <= MAX_TORRENT_BYTES, "Torrent file is too large");
        let name = torrent_name(&bytes)?;
        Ok(Link::Torrent { bytes, name })
    }

    pub fn name(&self) -> &str {
        match self {
            Link::Magnet { name, .. } | Link::Torrent { name, .. } => name,
        }
    }
}

/// The file that such an argument names, when it isn't a magnet link.
pub fn file_from_os_argument(arg: &str) -> Result<PathBuf> {
    let arg = arg.trim();
    if starts_with_ignore_case(arg, "file://") {
        return path_from_file_url(arg);
    }
    ensure!(!starts_with_ignore_case(arg, "magnet:"), "Not a file");
    Ok(PathBuf::from(arg))
}

/// True for command line arguments that look like something to send, so that
/// options and the program's own path are left alone.
pub fn looks_like_link(arg: &str) -> bool {
    starts_with_ignore_case(arg, "magnet:") || arg.to_ascii_lowercase().ends_with(".torrent")
}

pub fn check_magnet(uri: &str) -> Result<()> {
    ensure!(uri.len() <= MAX_MAGNET_BYTES, "Magnet link is too long");
    ensure!(starts_with_ignore_case(uri, "magnet:?"), "Not a magnet link");
    ensure!(uri.to_ascii_lowercase().replace("%3a", ":").contains("urn:bt"), "Magnet link has no torrent hash");
    // Default apps are started through a command line. A quote or a space here
    // could turn part of the link into extra arguments.
    ensure!(uri.chars().all(is_safe), "Magnet link contains unsafe characters");
    Ok(())
}

fn is_safe(c: char) -> bool {
    !(c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '<' | '>' | '^' | '`' | '|'))
}

fn escape_unsafe(uri: &str) -> String {
    let mut out = String::with_capacity(uri.len());
    for c in uri.chars() {
        if is_safe(c) {
            out.push(c);
        } else {
            let mut buf = [0; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

fn starts_with_ignore_case(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

fn magnet_name(uri: &str) -> String {
    let query = uri.split_once('?').map_or("", |(_, q)| q);
    let find = |key: &str| {
        query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| tidy(&percent_decode(&v.replace('+', " "))))
            .filter(|v| !v.is_empty())
    };
    find("dn").or_else(|| find("xt")).unwrap_or_else(|| "Magnet link".into())
}

fn tidy(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(300).collect::<String>().trim().to_string()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |x: u8| (x as char).to_digit(16).map(|d| d as u8);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn path_from_file_url(url: &str) -> Result<PathBuf> {
    let rest = &url["file://".len()..];
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    ensure!(path.starts_with('/'), "Only files on this computer can be sent");
    let decoded = percent_decode(path);
    // file:///C:/x on Windows
    if cfg!(windows) {
        return Ok(PathBuf::from(decoded.trim_start_matches('/')));
    }
    Ok(PathBuf::from(decoded))
}

/// A file name that is valid on Windows, macOS and Linux, without extension.
pub fn safe_file_stem(name: &str) -> String {
    let mut s: String =
        name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*%"#.contains(c) { '_' } else { c }).collect();
    while s.len() > 180 {
        s.pop();
    }
    let s = s.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
    let s = match s.len() > 8 && s.to_ascii_lowercase().ends_with(".torrent") {
        true => s[..s.len() - 8].to_string(),
        false => s,
    };
    let base = s.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT")));
    if s.is_empty() || reserved {
        format!("torrent_{s}")
    } else {
        s
    }
}

// --- bencode: just enough to prove a file is a torrent and read its name ---

fn torrent_name(b: &[u8]) -> Result<String> {
    let mut name = None;
    let mut has_info = false;
    let end = walk_dict(b, 0, |key, start| {
        if key == b"info" {
            has_info = true;
            walk_dict(b, start, |k, s| {
                // "name.utf-8" wins over "name" when both are present.
                if k == b"name.utf-8" || (k == b"name" && name.is_none()) {
                    let (v, _) = byte_string(b, s)?;
                    name = Some(tidy(&String::from_utf8_lossy(v)));
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    ensure!(has_info, "No torrent information found");
    ensure!(b[end..].iter().all(u8::is_ascii_whitespace), "Unexpected data at the end");
    Ok(name.filter(|n| !n.is_empty()).unwrap_or_else(|| "Torrent".into()))
}

fn walk_dict(b: &[u8], start: usize, mut f: impl FnMut(&[u8], usize) -> Result<()>) -> Result<usize> {
    ensure!(b.get(start) == Some(&b'd'), "Not a torrent file");
    let mut i = start + 1;
    while b.get(i) != Some(&b'e') {
        let (key, value) = byte_string(b, i)?;
        i = skip(b, value, 0)?;
        f(key, value)?;
    }
    Ok(i + 1)
}

fn skip(b: &[u8], i: usize, depth: u32) -> Result<usize> {
    ensure!(depth < 64, "Torrent file is nested too deeply");
    match b.get(i) {
        Some(b'i') => {
            let end = b[i..].iter().take(32).position(|&c| c == b'e').context("Broken number")?;
            Ok(i + end + 1)
        }
        Some(b'l') | Some(b'd') => {
            let mut j = i + 1;
            while b.get(j) != Some(&b'e') {
                j = skip(b, j, depth + 1)?;
            }
            Ok(j + 1)
        }
        Some(c) if c.is_ascii_digit() => Ok(byte_string(b, i)?.1),
        _ => bail!("Not a torrent file"),
    }
}

fn byte_string(b: &[u8], i: usize) -> Result<(&[u8], usize)> {
    let rest = b.get(i..).context("Torrent file is cut short")?;
    let colon = rest.iter().take(12).position(|&c| c == b':').context("Not a torrent file")?;
    let len: usize = std::str::from_utf8(&rest[..colon])?.parse().context("Not a torrent file")?;
    let start = i + colon + 1;
    let end = start.checked_add(len).context("Not a torrent file")?;
    Ok((b.get(start..end).context("Torrent file is cut short")?, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a";

    #[test]
    fn magnet_names() {
        let l = Link::magnet(&format!("{HASH}&dn=Big%20Buck+Bunny")).unwrap();
        assert_eq!(l.name(), "Big Buck Bunny");
        assert!(Link::magnet(HASH).unwrap().name().starts_with("urn:btih:"));
        assert!(Link::magnet(&format!("{HASH}&dn=100%")).unwrap().name() == "100%");
        assert!(Link::magnet(&format!("{HASH}&dn=a%2")).is_ok());
    }

    #[test]
    fn magnet_cannot_inject_arguments() {
        let raw = format!("{HASH}&dn=x\" --webui-port=1 \"");
        let Link::Magnet { uri, .. } = Link::magnet(&raw).unwrap() else { panic!() };
        assert!(!uri.contains('"') && !uri.contains(' '));
        assert!(check_magnet(&raw).is_err());
        assert!(check_magnet("https://example.com/?urn:bt").is_err());
        assert!(check_magnet("magnet:?dn=nothing").is_err());
        assert!(check_magnet("é").is_err());
    }

    #[test]
    fn torrents() {
        let t = b"d8:announce3:url4:infod6:lengthi5e4:name8:test.isoee".to_vec();
        assert_eq!(Link::torrent(t.clone()).unwrap().name(), "test.iso");
        for bad in [&b"MZ\x90"[..], b"", b"d", b"d4:infod", b"de", b"d4:info99999999999:ae", &t[..t.len() - 1]] {
            assert!(Link::torrent(bad.to_vec()).is_err(), "{bad:?}");
        }
        let mut trailing = t;
        trailing.extend(b"#!/bin/sh");
        assert!(Link::torrent(trailing).is_err());
        assert!(Link::torrent([b"d4:info".to_vec(), vec![b'l'; 100_000]].concat()).is_err());
    }

    #[test]
    fn file_names() {
        assert_eq!(safe_file_stem("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_file_stem("a.torrent"), "a");
        assert_eq!(safe_file_stem("con"), "torrent_con");
        assert_eq!(safe_file_stem("..."), "torrent_");
        assert!(safe_file_stem(&"é".repeat(500)).len() <= 180);
    }

    #[test]
    #[cfg(unix)]
    fn file_urls() {
        assert_eq!(path_from_file_url("file:///tmp/a%20b.torrent").unwrap(), PathBuf::from("/tmp/a b.torrent"));
        assert!(path_from_file_url("file://server/share.torrent").is_err());
    }
}
