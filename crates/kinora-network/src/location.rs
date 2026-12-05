//! `smb://host[:port]/share[/path]` addresses. Credentials never appear in
//! them: a URI with a user or password part is refused.

use crate::{NetworkError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmbLocation {
    pub host: String,
    pub port: u16,
    pub share: String,
    /// Path inside the share, `/`-separated, without leading or trailing `/`.
    pub path: String,
}

impl SmbLocation {
    pub fn parse(uri: &str) -> Result<Self> {
        let bad = |why: &str| NetworkError::InvalidAddress(format!("{uri}: {why}"));
        let rest = uri
            .trim()
            .strip_prefix("smb://")
            .or_else(|| uri.trim().strip_prefix("\\\\"))
            .ok_or_else(|| bad("expected smb://server/share"))?;
        let rest = rest.replace('\\', "/");
        let (authority, path) = rest.split_once('/').unwrap_or((&rest, ""));
        if authority.contains('@') {
            return Err(bad(
                "put the user name in its own field, not in the address",
            ));
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) if !h.contains(']') || h.ends_with(']') => {
                (h.to_string(), p.parse().map_err(|_| bad("invalid port"))?)
            }
            _ => (authority.to_string(), 445),
        };
        if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c == '/') {
            return Err(bad("missing server name"));
        }
        let mut parts = path.split('/').filter(|p| !p.is_empty());
        let share = parts
            .next()
            .ok_or_else(|| bad("missing share name"))?
            .to_string();
        let path: Vec<&str> = parts.collect();
        if path.iter().any(|p| *p == ".." || *p == ".") {
            return Err(bad("the path cannot contain . or .."));
        }
        Ok(Self {
            host,
            port,
            share,
            path: path.join("/"),
        })
    }

    /// `host:port`, as the SMB client connects to it.
    pub fn addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// The canonical URI (default port left out).
    pub fn uri(&self) -> String {
        let port = if self.port == 445 {
            String::new()
        } else {
            format!(":{}", self.port)
        };
        let path = if self.path.is_empty() {
            String::new()
        } else {
            format!("/{}", self.path)
        };
        format!("smb://{}{port}/{}{path}", self.host, self.share)
    }

    /// The same share, at `relative` below this location's path.
    pub fn join(&self, relative: &str) -> Result<Self> {
        let mut parts: Vec<&str> = self.path.split('/').filter(|p| !p.is_empty()).collect();
        for p in relative.split(['/', '\\']).filter(|p| !p.is_empty()) {
            if p == ".." || p == "." {
                return Err(NetworkError::InvalidAddress(format!(
                    "{relative}: the path cannot contain . or .."
                )));
            }
            parts.push(p);
        }
        Ok(Self {
            path: parts.join("/"),
            ..self.clone()
        })
    }

    /// Whether `other` is this location or lies below it.
    pub fn contains(&self, other: &SmbLocation) -> bool {
        self.host.eq_ignore_ascii_case(&other.host)
            && self.port == other.port
            && self.share.eq_ignore_ascii_case(&other.share)
            && (self.path.is_empty()
                || other.path == self.path
                || other.path.starts_with(&format!("{}/", self.path)))
    }

    /// The path of `other` below this location (`""` for the location
    /// itself), or `None` when it is not inside it.
    pub fn relative(&self, other: &SmbLocation) -> Option<String> {
        if !self.contains(other) {
            return None;
        }
        let rest = other.path.strip_prefix(&self.path).unwrap_or(&other.path);
        Some(rest.trim_start_matches('/').to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints_addresses() {
        let l = SmbLocation::parse("smb://nas.local/media/Movies/2019").unwrap();
        assert_eq!(
            (l.host.as_str(), l.port, l.share.as_str(), l.path.as_str()),
            ("nas.local", 445, "media", "Movies/2019")
        );
        assert_eq!(l.uri(), "smb://nas.local/media/Movies/2019");
        assert_eq!(l.addr(), "nas.local:445");
        let p = SmbLocation::parse("smb://127.0.0.1:4455/media/").unwrap();
        assert_eq!((p.port, p.path.as_str()), (4455, ""));
        assert_eq!(p.uri(), "smb://127.0.0.1:4455/media");
        let unc = SmbLocation::parse(r"\\server\share\dir").unwrap();
        assert_eq!(unc.uri(), "smb://server/share/dir");
        let j = p.join("Movies/Heat (1995)/Heat.mkv").unwrap();
        assert_eq!(j.path, "Movies/Heat (1995)/Heat.mkv");
        assert!(p.contains(&j) && !j.contains(&p));
        assert_eq!(
            p.relative(&j).as_deref(),
            Some("Movies/Heat (1995)/Heat.mkv")
        );
        let movies = p.join("Movies").unwrap();
        assert_eq!(movies.relative(&j).as_deref(), Some("Heat (1995)/Heat.mkv"));
        assert_eq!(movies.relative(&movies).as_deref(), Some(""));
        assert_eq!(j.relative(&p), None);
        let other = SmbLocation::parse("smb://127.0.0.1:4455/media/Moviesextra/x.mkv").unwrap();
        assert_eq!(movies.relative(&other), None);
    }

    #[test]
    fn refuses_credentials_and_traversal() {
        for bad in [
            "smb://user:pw@nas/media",
            "http://nas/media",
            "smb://nas",
            "smb:///media",
            "smb://nas/media/../etc",
        ] {
            assert!(SmbLocation::parse(bad).is_err(), "{bad}");
        }
        let l = SmbLocation::parse("smb://nas/media").unwrap();
        assert!(l.join("../x").is_err());
    }
}
