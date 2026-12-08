//! DLNA/UPnP media servers (minidlna/ReadyMedia, Gerbera, NAS media servers,
//! Plex and Jellyfin's DLNA plugins): found with SSDP, browsed through the
//! UPnP ContentDirectory service. Their files are plain HTTP URLs that mpv
//! plays directly, so no proxy and no credentials are involved.
//!
//! Everything a device on the network sends is untrusted: answers are read
//! with size limits and timeouts, their XML within the caps below (so a
//! hostile description or listing cannot make discovery slow or hold more
//! memory than that), and Kinora only talks to the address the answer came
//! from. A discovery answer whose description URL points at another host
//! and a control URL on another host are refused; file URLs must be on the
//! server's host or on a private (local network) address.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::Url;
use serde::Serialize;
use tokio::net::UdpSocket;
use tokio::time::Instant;

use crate::{NetworkError, Result};

const SSDP_ADDR: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 255, 250)), 1900);
const MEDIA_SERVER: &str = "urn:schemas-upnp-org:device:MediaServer:1";
const CONTENT_DIRECTORY: &str = "urn:schemas-upnp-org:service:ContentDirectory:1";
/// Largest device description or Browse answer read, and the most of one
/// that is parsed.
const MAX_BODY: usize = 8 << 20;
/// Most servers kept from one search.
const MAX_SERVERS: usize = 64;
/// Most entries read from one container.
const MAX_ENTRIES: usize = 10_000;
/// Most XML elements kept from one description or listing. An entry takes
/// four (`item`, `title`, `class`, `res`), so a full [`MAX_ENTRIES`] page
/// fits; an element past this is not built, which keeps a file of tiny
/// elements from costing more memory than that.
const MAX_ELEMENTS: usize = 50_000;
/// Deepest XML nesting kept. A description nests four levels (`root`,
/// `device`, `serviceList`, `service`) and an entry three; deeper input is
/// cut, so the tree walk never recurses further either.
const MAX_DEPTH: usize = 32;
/// Most attributes kept on one element (`res` has eleven, an `item` four).
const MAX_ATTRS: usize = 32;
const PAGE: usize = 200;

/// The first [`MAX_BODY`] bytes of `text`, cut on a character boundary.
fn head(text: &str) -> &str {
    if text.len() <= MAX_BODY {
        return text;
    }
    text.get(..MAX_BODY).unwrap_or_else(|| {
        let mut end = MAX_BODY;
        // At most three continuation bytes, so the loop always terminates.
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    })
}

/// A media server on the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DlnaServer {
    /// The device description URL; identifies the server.
    pub location: String,
    pub name: String,
    pub udn: String,
    pub model: Option<String>,
    #[serde(skip)]
    pub control_url: String,
}

/// A container (folder) or item in a server's content directory.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DlnaEntry {
    pub id: String,
    pub title: String,
    pub is_dir: bool,
    /// `video`, `audio`, `image` or `None` for other things.
    pub kind: Option<&'static str>,
    /// The file's HTTP URL (items only, when the server offers one on its
    /// own host or a local address).
    pub url: Option<String>,
    pub size: Option<u64>,
    pub duration_ms: Option<i64>,
    pub child_count: Option<u64>,
}

impl DlnaEntry {
    /// Whether the player can open it.
    pub fn playable(&self) -> bool {
        self.url.is_some() && matches!(self.kind, Some("video" | "audio"))
    }
}

// ---------------------------------------------------------------- discovery

/// The `LOCATION` of an SSDP answer, when it is an `http://` URL on the
/// host that sent the answer. Both `\r\n` and a bare `\n` end a line; some
/// servers send the latter. A datagram is cut at the receiver's buffer, so
/// an answer too large to arrive whole names no location.
fn answer_location(datagram: &[u8], from: IpAddr) -> Option<String> {
    let text = std::str::from_utf8(datagram).ok()?;
    let mut lines = text.split('\n').map(|l| l.trim_end_matches('\r'));
    let status = lines.next()?.trim();
    if !status.starts_with("HTTP/1.1 200") && !status.starts_with("NOTIFY ") {
        return None;
    }
    let location = lines.find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("location").then(|| v.trim())
    })?;
    let url = Url::parse(location).ok()?;
    let host_ip: IpAddr = match url.host()? {
        url::Host::Ipv4(a) => IpAddr::V4(a),
        url::Host::Ipv6(a) => IpAddr::V6(a),
        url::Host::Domain(_) => return None,
    };
    (url.scheme() == "http" && host_ip == from).then(|| url.to_string())
}

/// Search the local network for media servers for `wait` and return their
/// description URLs. The search is sent with a multicast TTL of 2, so it
/// stays on the local network.
pub async fn discover(wait: Duration) -> Result<Vec<String>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.set_multicast_ttl_v4(2)?;
    let mx = wait.as_secs().clamp(1, 5);
    let search = format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: {mx}\r\nST: {MEDIA_SERVER}\r\nUSER-AGENT: Kinora/{} UPnP/1.1\r\n\r\n",
        env!("CARGO_PKG_VERSION")
    );
    // UDP may drop a datagram; servers answer each search.
    for _ in 0..2 {
        socket
            .send_to(search.as_bytes(), SSDP_ADDR)
            .await
            .map_err(|e| NetworkError::Unreachable(format!("cannot send the search: {e}")))?;
    }
    let deadline = Instant::now() + wait;
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut buf = [0u8; 2048];
    while found.len() < MAX_SERVERS {
        let Ok(answer) = tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await else {
            break;
        };
        let (n, from) = answer?;
        if let Some(location) = answer_location(&buf[..n], from.ip())
            && seen.insert(location.clone())
        {
            found.push(location);
        }
    }
    Ok(found)
}

// ---------------------------------------------------------------- XML

/// A minimal element tree; enough for device descriptions, SOAP answers
/// and DIDL-Lite.
#[derive(Debug, Default)]
struct Node {
    /// Local name (namespace prefix dropped), as written.
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    fn child_text(&self, name: &str) -> Option<&str> {
        self.child(name)
            .map(|c| c.text.trim())
            .filter(|t| !t.is_empty())
    }
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    /// Every descendant (depth first) called `name`.
    fn descendants<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.descendants(name, out);
        }
    }
}

/// The name of a predefined entity.
fn entity(name: &[u8]) -> Option<char> {
    Some(match name {
        b"amp" => '&',
        b"lt" => '<',
        b"gt" => '>',
        b"quot" => '"',
        b"apos" => '\'',
        _ => return None,
    })
}

/// Parse XML within the caps above. Input past a cap is cut, as a truncated
/// answer is, so what was read is kept. Text that is not XML is only a text
/// node, so it fails at the caller that needs an element and nowhere here.
fn parse_xml(xml: &str) -> Result<Node> {
    let bad = |e: String| NetworkError::Unreachable(format!("the server sent invalid XML: {e}"));
    let mut reader = Reader::from_str(head(xml));
    let mut stack = vec![Node::default()];
    let open = |e: &quick_xml::events::BytesStart| Node {
        name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
        attrs: e
            .attributes()
            .flatten()
            .take(MAX_ATTRS)
            .map(|a| {
                (
                    String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned(),
                    a.unescape_value()
                        .map(|v| v.into_owned())
                        .unwrap_or_default(),
                )
            })
            .collect(),
        ..Node::default()
    };
    let mut elements = 0;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if elements >= MAX_ELEMENTS || stack.len() > MAX_DEPTH {
                    break;
                }
                elements += 1;
                stack.push(open(&e));
            }
            Ok(Event::Empty(e)) => {
                if elements >= MAX_ELEMENTS {
                    break;
                }
                elements += 1;
                let node = open(&e);
                stack.last_mut().expect("root").children.push(node);
            }
            Ok(Event::End(_)) => {
                if stack.len() > 1 {
                    let node = stack.pop().expect("checked");
                    stack.last_mut().expect("root").children.push(node);
                }
            }
            Ok(Event::Text(t)) => {
                let text = t.decode().map_err(|e| bad(e.to_string()))?;
                stack.last_mut().expect("root").text.push_str(&text);
            }
            Ok(Event::CData(t)) => {
                let text = t.decode().map_err(|e| bad(e.to_string()))?;
                stack.last_mut().expect("root").text.push_str(&text);
            }
            Ok(Event::GeneralRef(r)) => {
                let top = stack.last_mut().expect("root");
                let resolved = if r.is_char_ref() {
                    r.resolve_char_ref().ok().flatten()
                } else {
                    entity(r.as_ref())
                };
                match resolved {
                    Some(c) => top.text.push(c),
                    // An invalid or unknown reference stays as written.
                    None => {
                        top.text.push('&');
                        top.text.push_str(&String::from_utf8_lossy(&r));
                        top.text.push(';');
                    }
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(bad(e.to_string())),
        }
    }
    while stack.len() > 1 {
        let node = stack.pop().expect("checked");
        stack.last_mut().expect("root").children.push(node);
    }
    Ok(stack.pop().expect("root"))
}

// ---------------------------------------------------------------- description

fn same_host(a: &Url, b: &Url) -> bool {
    a.host_str().map(str::to_ascii_lowercase) == b.host_str().map(str::to_ascii_lowercase)
}

/// A loopback, private or link-local address: a server often names its
/// files by its own LAN address, which differs from the one it was reached
/// at when it has several.
fn local_ip(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(a)) => a.is_private() || a.is_loopback() || a.is_link_local(),
        Some(url::Host::Ipv6(a)) => {
            a.is_loopback()
                || (a.segments()[0] & 0xfe00) == 0xfc00
                || (a.segments()[0] & 0xffc0) == 0xfe80
        }
        _ => false,
    }
}

/// Read a device description. Fails unless it offers a ContentDirectory
/// service on the description's own host.
pub(crate) fn parse_description(location: &str, xml: &str) -> Result<DlnaServer> {
    let base = Url::parse(location).map_err(|e| NetworkError::InvalidAddress(e.to_string()))?;
    let root = parse_xml(xml)?;
    let Some(rootnode) = root.child("root") else {
        return Err(NetworkError::Unreachable(
            "not a UPnP device description".into(),
        ));
    };
    let url_base = rootnode
        .child_text("URLBase")
        .and_then(|u| Url::parse(u).ok())
        .filter(|u| same_host(u, &base))
        .unwrap_or_else(|| base.clone());
    let mut devices = Vec::new();
    rootnode.descendants("device", &mut devices);
    for device in devices {
        let Some(list) = device.child("serviceList") else {
            continue;
        };
        let control = list
            .children
            .iter()
            .filter(|s| s.name == "service")
            .find(|s| {
                s.child_text("serviceType").is_some_and(|t| {
                    t.starts_with("urn:schemas-upnp-org:service:ContentDirectory:")
                })
            })
            .and_then(|s| s.child_text("controlURL"));
        let Some(control) = control else { continue };
        let control = url_base
            .join(control)
            .map_err(|e| NetworkError::Unreachable(format!("bad control URL: {e}")))?;
        if !same_host(&control, &base) || !matches!(control.scheme(), "http" | "https") {
            return Err(NetworkError::Unreachable(
                "the server's control URL is on another host".into(),
            ));
        }
        let name = device
            .child_text("friendlyName")
            .unwrap_or(base.host_str().unwrap_or("Media server"))
            .chars()
            .take(200)
            .collect();
        return Ok(DlnaServer {
            location: base.to_string(),
            name,
            udn: device.child_text("UDN").unwrap_or_default().to_string(),
            model: device
                .child_text("modelName")
                .map(|m| m.chars().take(200).collect()),
            control_url: control.to_string(),
        });
    }
    Err(NetworkError::NotFound(
        "this device has no media library (no ContentDirectory service)".into(),
    ))
}

// ---------------------------------------------------------------- browse

/// `H:MM:SS(.fff)` as milliseconds. A duration that is negative or too
/// large to hold is not one.
fn parse_duration(d: &str) -> Option<i64> {
    let mut parts = d.trim().split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let h: i64 = h.trim_start_matches('+').parse().ok()?;
    let m: i64 = m.parse().ok()?;
    let s: f64 = s.split('/').next()?.parse().ok()?;
    if h < 0 || !(0..60).contains(&m) || !(0.0..61.0).contains(&s) {
        return None;
    }
    h.checked_mul(3_600_000)?
        .checked_add(m * 60_000)?
        .checked_add((s * 1000.0).round() as i64)
}

fn kind_of(class: &str) -> Option<&'static str> {
    let c = class.to_ascii_lowercase();
    if c.starts_with("object.item.videoitem") {
        Some("video")
    } else if c.starts_with("object.item.audioitem") {
        Some("audio")
    } else if c.starts_with("object.item.imageitem") {
        Some("image")
    } else {
        None
    }
}

/// Parse DIDL-Lite, keeping at most [`MAX_ENTRIES`]. File URLs neither on
/// `server`'s host nor on a local address are dropped.
pub(crate) fn parse_didl(xml: &str, server: &Url) -> Result<Vec<DlnaEntry>> {
    let root = parse_xml(xml)?;
    let Some(didl) = root.child("DIDL-Lite") else {
        return Err(NetworkError::Unreachable(
            "the server sent no DIDL-Lite listing".into(),
        ));
    };
    let mut out = Vec::new();
    for n in &didl.children {
        if out.len() >= MAX_ENTRIES {
            break;
        }
        let is_dir = match n.name.as_str() {
            "container" => true,
            "item" => false,
            _ => continue,
        };
        let Some(id) = n.attr("id").filter(|i| !i.is_empty()) else {
            continue;
        };
        let title = n
            .child_text("title")
            .unwrap_or(id)
            .chars()
            .take(500)
            .collect();
        let class = n.child_text("class").unwrap_or_default();
        let res = (!is_dir)
            .then(|| {
                n.children.iter().filter(|c| c.name == "res").find_map(|r| {
                    let http = r
                        .attr("protocolInfo")
                        .is_none_or(|p| p.starts_with("http-get:"));
                    let url = Url::parse(r.text.trim()).ok()?;
                    (http
                        && matches!(url.scheme(), "http" | "https")
                        && (same_host(&url, server) || local_ip(&url)))
                    .then_some((r, url))
                })
            })
            .flatten();
        out.push(DlnaEntry {
            id: id.to_string(),
            title,
            is_dir,
            kind: if is_dir { None } else { kind_of(class) },
            url: res.as_ref().map(|(_, u)| u.to_string()),
            size: res.as_ref().and_then(|(r, _)| r.attr("size")?.parse().ok()),
            duration_ms: res
                .as_ref()
                .and_then(|(r, _)| parse_duration(r.attr("duration")?)),
            child_count: n.attr("childCount").and_then(|c| c.parse().ok()),
        });
    }
    Ok(out)
}

/// The DIDL text, NumberReturned and TotalMatches of a Browse answer, or
/// the UPnP error of a fault.
fn parse_browse_response(xml: &str) -> Result<(String, usize, usize)> {
    let root = parse_xml(xml)?;
    let mut faults = Vec::new();
    root.descendants("UPnPError", &mut faults);
    if let Some(f) = faults.first() {
        let code = f.child_text("errorCode").unwrap_or("?");
        let desc = f.child_text("errorDescription").unwrap_or("");
        return Err(match code {
            "701" => NetworkError::NotFound(
                format!("no such folder on the server {desc}")
                    .trim()
                    .to_string(),
            ),
            _ => NetworkError::Unreachable(
                format!("the server refused to list the folder (UPnP error {code} {desc})")
                    .trim()
                    .to_string(),
            ),
        });
    }
    let mut responses = Vec::new();
    root.descendants("BrowseResponse", &mut responses);
    let r = responses
        .first()
        .ok_or_else(|| NetworkError::Unreachable("the server sent no Browse answer".into()))?;
    let num = |n| r.child_text(n).and_then(|t| t.parse().ok()).unwrap_or(0);
    Ok((
        r.child_text("Result").unwrap_or_default().to_string(),
        num("NumberReturned"),
        num("TotalMatches"),
    ))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// HTTP for descriptions and the ContentDirectory service.
#[derive(Clone)]
pub struct DlnaClient {
    client: reqwest::Client,
}

impl Default for DlnaClient {
    fn default() -> Self {
        Self::new()
    }
}

impl DlnaClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!(
                "Kinora/",
                env!("CARGO_PKG_VERSION"),
                " UPnP/1.1 DLNADOC/1.50"
            ))
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            // Media servers are on the local network; a system proxy would
            // not reach them.
            .no_proxy()
            .build()
            .expect("the HTTP client can be built");
        Self { client }
    }

    async fn body(response: reqwest::Response) -> Result<String> {
        if response
            .content_length()
            .is_some_and(|l| l as usize > MAX_BODY)
        {
            return Err(NetworkError::Unreachable(
                "the server's answer is too large".into(),
            ));
        }
        let mut response = response;
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| NetworkError::Unreachable(e.to_string()))?
        {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_BODY {
                return Err(NetworkError::Unreachable(
                    "the server's answer is too large".into(),
                ));
            }
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Fetch and read a server's description.
    pub async fn describe(&self, location: &str) -> Result<DlnaServer> {
        let url = Url::parse(location).map_err(|e| NetworkError::InvalidAddress(e.to_string()))?;
        if url.scheme() != "http" {
            return Err(NetworkError::InvalidAddress(
                "a UPnP description address starts with http://".into(),
            ));
        }
        let response = self
            .client
            .get(url.clone())
            .send()
            .await
            .map_err(|e| NetworkError::Unreachable(e.to_string()))?;
        if !response.status().is_success() {
            return Err(NetworkError::Unreachable(format!(
                "the device answered {}",
                response.status()
            )));
        }
        parse_description(url.as_str(), &Self::body(response).await?)
    }

    /// The children of container `object_id` (`"0"` is the root).
    pub async fn browse(&self, server: &DlnaServer, object_id: &str) -> Result<Vec<DlnaEntry>> {
        let control = Url::parse(&server.control_url)
            .map_err(|e| NetworkError::InvalidAddress(e.to_string()))?;
        let mut out = Vec::new();
        loop {
            let body = format!(
                r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:Browse xmlns:u="{CONTENT_DIRECTORY}"><ObjectID>{}</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag><Filter>*</Filter><StartingIndex>{}</StartingIndex><RequestedCount>{PAGE}</RequestedCount><SortCriteria></SortCriteria></u:Browse></s:Body></s:Envelope>"#,
                xml_escape(object_id),
                out.len()
            );
            let response = self
                .client
                .post(control.clone())
                .header("Content-Type", r#"text/xml; charset="utf-8""#)
                .header("SOAPAction", format!(r#""{CONTENT_DIRECTORY}#Browse""#))
                .body(body)
                .send()
                .await
                .map_err(|e| NetworkError::Unreachable(e.to_string()))?;
            let status = response.status();
            let text = Self::body(response).await?;
            // A SOAP fault comes with status 500 and says what went wrong.
            let parsed = parse_browse_response(&text);
            if !status.is_success() && parsed.is_ok() {
                return Err(NetworkError::Unreachable(format!(
                    "the server answered {status}"
                )));
            }
            let (didl, returned, total) = parsed?;
            let page = if didl.trim().is_empty() {
                Vec::new()
            } else {
                parse_didl(&didl, &control)?
            };
            let got = page.len();
            out.extend(page);
            if got == 0 || returned == 0 || out.len() >= total || out.len() >= MAX_ENTRIES {
                break;
            }
        }
        out.truncate(MAX_ENTRIES);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_answers_must_point_at_their_sender() {
        let answer = b"HTTP/1.1 200 OK\r\nST: urn:schemas-upnp-org:device:MediaServer:1\r\nlocation: http://192.168.1.5:8200/rootDesc.xml\r\n\r\n";
        let from: IpAddr = "192.168.1.5".parse().unwrap();
        assert_eq!(
            answer_location(answer, from).as_deref(),
            Some("http://192.168.1.5:8200/rootDesc.xml")
        );
        assert_eq!(
            answer_location(answer, "192.168.1.6".parse().unwrap()),
            None,
            "another host"
        );
        let named = b"HTTP/1.1 200 OK\r\nLOCATION: http://nas.local:8200/d.xml\r\n\r\n";
        assert_eq!(answer_location(named, from), None, "names are not resolved");
        let https = b"HTTP/1.1 200 OK\r\nLOCATION: file:///etc/passwd\r\n\r\n";
        assert_eq!(answer_location(https, from), None);
        assert_eq!(answer_location(b"garbage", from), None);
    }

    const DESC: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0"><device><deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType>
<friendlyName>Living &amp; Room</friendlyName><modelName>MiniDLNA</modelName><UDN>uuid:1234</UDN>
<serviceList><service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType><controlURL>/ctl/ConnectionMgr</controlURL></service>
<service><serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType><controlURL>/ctl/ContentDir</controlURL></service></serviceList></device></root>"#;

    #[test]
    fn descriptions_name_the_server_and_its_control_url() {
        let s = parse_description("http://10.0.0.2:8200/rootDesc.xml", DESC).unwrap();
        assert_eq!(s.name, "Living & Room");
        assert_eq!(s.udn, "uuid:1234");
        assert_eq!(s.model.as_deref(), Some("MiniDLNA"));
        assert_eq!(s.control_url, "http://10.0.0.2:8200/ctl/ContentDir");

        let elsewhere = DESC.replace("/ctl/ContentDir", "http://10.0.0.99/ctl");
        assert!(parse_description("http://10.0.0.2:8200/rootDesc.xml", &elsewhere).is_err());
        let printer = DESC.replace("ContentDirectory", "PrintBasic");
        assert!(matches!(
            parse_description("http://10.0.0.2:8200/d.xml", &printer),
            Err(NetworkError::NotFound(_))
        ));
    }

    #[test]
    fn didl_listings() {
        let didl = r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/">
<container id="64$0" parentID="64" childCount="2"><dc:title>Movies</dc:title><upnp:class>object.container.storageFolder</upnp:class></container>
<item id="64$0$1" parentID="64$0"><dc:title>Heat &amp; Dust</dc:title><upnp:class>object.item.videoItem</upnp:class>
<res protocolInfo="http-get:*:video/x-matroska:*" size="6500000" duration="0:01:02.500">http://10.0.0.2:8200/MediaItems/22.mkv</res></item>
<item id="x" parentID="64$0"><dc:title>Elsewhere</dc:title><upnp:class>object.item.videoItem</upnp:class>
<res protocolInfo="http-get:*:video/mp4:*">http://203.0.113.9/a.mp4</res></item>
<item id="lan" parentID="64$0"><dc:title>Other address</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class>
<res protocolInfo="http-get:*:audio/flac:*">http://192.168.1.20:8200/MediaItems/9.flac</res></item>
<item id="p" parentID="64$0"><dc:title>Poster</dc:title><upnp:class>object.item.imageItem.photo</upnp:class>
<res protocolInfo="http-get:*:image/jpeg:*">http://10.0.0.2:8200/a.jpg</res></item>
</DIDL-Lite>"#;
        let server = Url::parse("http://10.0.0.2:8200/ctl/ContentDir").unwrap();
        let e = parse_didl(didl, &server).unwrap();
        assert_eq!(e.len(), 5);
        assert!(e[0].is_dir && e[0].child_count == Some(2) && e[0].title == "Movies");
        assert_eq!(e[1].title, "Heat & Dust");
        assert_eq!(
            e[1].url.as_deref(),
            Some("http://10.0.0.2:8200/MediaItems/22.mkv")
        );
        assert_eq!(
            (e[1].size, e[1].duration_ms),
            (Some(6_500_000), Some(62_500))
        );
        assert!(e[1].playable());
        assert!(
            e[2].url.is_none() && !e[2].playable(),
            "a file URL on another host is dropped"
        );
        assert!(
            e[3].playable() && e[3].kind == Some("audio"),
            "the server's LAN address"
        );
        assert!(
            e[4].url.is_some() && !e[4].playable(),
            "images are not played"
        );
    }

    #[test]
    fn browse_answers_and_faults() {
        let ok = r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:BrowseResponse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1"><Result>&lt;DIDL-Lite&gt;&lt;container id="1"&gt;&lt;dc:title&gt;A &amp;amp; B&lt;/dc:title&gt;&lt;/container&gt;&lt;/DIDL-Lite&gt;</Result><NumberReturned>1</NumberReturned><TotalMatches>3</TotalMatches></u:BrowseResponse></s:Body></s:Envelope>"#;
        let (didl, n, total) = parse_browse_response(ok).unwrap();
        assert_eq!((n, total), (1, 3));
        let e = parse_didl(&didl, &Url::parse("http://h/").unwrap()).unwrap();
        assert_eq!(e[0].title, "A & B");

        let fault = r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><s:Fault><detail><UPnPError xmlns="urn:schemas-upnp-org:control-1-0"><errorCode>701</errorCode><errorDescription>No such object</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>"#;
        assert!(matches!(
            parse_browse_response(fault),
            Err(NetworkError::NotFound(_))
        ));
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("1:02:03.5"), Some(3_723_500));
        assert_eq!(parse_duration("0:00:10"), Some(10_000));
        assert_eq!(parse_duration("10:00:00"), Some(36_000_000));
        assert_eq!(parse_duration("0:61:00"), None);
        assert_eq!(parse_duration("nonsense"), None);
        // A negative or unreadably large duration does not overflow.
        assert_eq!(parse_duration("-1:00:00"), None);
        assert_eq!(parse_duration("1:-5:10"), None);
        assert_eq!(parse_duration("9223372036854775807:00:00"), None);
        assert_eq!(parse_duration("0:00:inf"), None);
        assert_eq!(parse_duration("0:00:nan"), None);
    }

    fn server() -> Url {
        Url::parse("http://10.0.0.2:8200/ctl/ContentDir").unwrap()
    }

    #[test]
    fn discovery_answers_with_bare_line_feeds_are_read() {
        let from: IpAddr = "192.168.1.5".parse().unwrap();
        let lf = b"HTTP/1.1 200 OK\nST: urn:schemas-upnp-org:device:MediaServer:1\nLocation: http://192.168.1.5:8200/d.xml\n\n";
        assert_eq!(
            answer_location(lf, from).as_deref(),
            Some("http://192.168.1.5:8200/d.xml")
        );
    }

    #[test]
    fn a_huge_discovery_answer_is_read_in_bounded_time() {
        let from: IpAddr = "192.168.1.5".parse().unwrap();
        let mut answer = b"HTTP/1.1 200 OK\r\n".to_vec();
        for i in 0..100_000 {
            answer.extend_from_slice(format!("X-Header-{i}: value\r\n").as_bytes());
        }
        answer.extend_from_slice(b"LOCATION: http://192.168.1.5:8200/d.xml\r\n\r\n");
        let started = std::time::Instant::now();
        assert_eq!(
            answer_location(&answer, from).as_deref(),
            Some("http://192.168.1.5:8200/d.xml")
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{started:?}");
    }

    #[test]
    fn odd_discovery_answers_are_ignored() {
        let from: IpAddr = "192.168.1.5".parse().unwrap();
        for answer in [
            &b"HTTP/1.1 404 Not Found\r\nLOCATION: http://192.168.1.5/x\r\n\r\n"[..],
            b"HTTP/1.1 200 OK\r\nLOCATION: https://192.168.1.5/x\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nLOCATION: file:///etc/passwd\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nLOCATION: http:///x\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nLOCATION http://192.168.1.5/x\r\n\r\n",
            b"HTTP/1.1 200 OK",
            b"\xff\xfe\x00garbage",
            b"",
        ] {
            assert_eq!(answer_location(answer, from), None, "{answer:?}");
        }
        // Thousands of answers in one datagram: the first location counts.
        let mut many = b"HTTP/1.1 200 OK\r\n".to_vec();
        for _ in 0..10_000 {
            many.extend_from_slice(b"LOCATION: http://192.168.1.5:1/x\r\n");
        }
        let started = std::time::Instant::now();
        assert_eq!(
            answer_location(&many, from).as_deref(),
            Some("http://192.168.1.5:1/x")
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{started:?}");
    }

    #[test]
    fn a_huge_listing_is_cut_at_max_body() {
        let mut xml = String::from(
            r#"<DIDL-Lite><item id="first"><dc:title>First</dc:title><upnp:class>object.item.videoItem</upnp:class></item><x>"#,
        );
        xml.push_str(&"a".repeat(MAX_BODY));
        xml.push_str(r#"</x><item id="last"><dc:title>Last</dc:title></item></DIDL-Lite>"#);
        let started = std::time::Instant::now();
        let e = parse_didl(&xml, &server()).unwrap();
        assert_eq!(
            e.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
            ["First"],
            "an entry past the body cap is not read"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{started:?}");
    }

    #[test]
    fn more_than_max_entries_are_not_kept() {
        let mut xml = String::from("<DIDL-Lite>");
        for i in 0..(MAX_ENTRIES + 100) {
            xml.push_str(&format!(
                r#"<item id="{i}"><dc:title>{i}</dc:title><upnp:class>object.item.videoItem</upnp:class></item>"#
            ));
        }
        xml.push_str("</DIDL-Lite>");
        let started = std::time::Instant::now();
        let e = parse_didl(&xml, &server()).unwrap();
        assert_eq!(e.len(), MAX_ENTRIES);
        assert_eq!(
            (e[0].title.as_str(), e[MAX_ENTRIES - 1].title.as_str()),
            ("0", "9999")
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{started:?}");
    }

    #[test]
    fn more_than_max_elements_are_not_read() {
        let mut xml = String::from("<DIDL-Lite>");
        xml.push_str(&"<a/>".repeat(MAX_ELEMENTS));
        xml.push_str(r#"<item id="x"><dc:title>Hidden</dc:title></item></DIDL-Lite>"#);
        let started = std::time::Instant::now();
        let e = parse_didl(&xml, &server()).unwrap();
        assert!(e.is_empty(), "an entry past the element cap is not read");
        assert!(started.elapsed() < Duration::from_secs(2), "{started:?}");
    }

    #[test]
    fn more_than_max_attributes_are_not_kept() {
        let mut xml = String::from("<DIDL-Lite><item");
        for i in 0..MAX_ATTRS {
            xml.push_str(&format!(" a{i}=\"{i}\""));
        }
        xml.push_str(r#" id="late"><dc:title>Late</dc:title></item></DIDL-Lite>"#);
        assert!(
            parse_didl(&xml, &server()).unwrap().is_empty(),
            "an id past the attribute cap is not read"
        );
    }

    #[test]
    fn deep_nesting_does_not_panic() {
        let mut xml = String::from("<root>");
        xml.push_str(&"<device>".repeat(100_000));
        xml.push_str(
            "<serviceList><service><serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType><controlURL>/ctl</controlURL></service></serviceList>",
        );
        xml.push_str(&"</device>".repeat(100_000));
        xml.push_str("</root>");
        let started = std::time::Instant::now();
        // The walk over devices recurses, so without the depth cap this tree
        // would overflow the stack.
        let r = parse_description("http://10.0.0.2:8200/d.xml", &xml);
        assert!(
            matches!(r, Err(NetworkError::NotFound(_))),
            "a service nested deeper than the cap is not read: {r:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{started:?}");
    }

    #[test]
    fn a_truncated_listing_keeps_what_was_read() {
        let xml = r#"<DIDL-Lite><item id="1"><dc:title>Half</dc:title><upnp:class>object.item.videoItem</upnp:class><res protocolInfo="http-get:*:video/mp4:*">http://10.0.0.2:8200/a.mp4</res>"#;
        let e = parse_didl(xml, &server()).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].title, "Half");
        assert_eq!(e[0].url.as_deref(), Some("http://10.0.0.2:8200/a.mp4"));
        assert!(e[0].playable());
    }

    #[test]
    fn a_huge_description_is_cut_at_max_body() {
        let mut xml = String::from("<root><device><friendlyName>Huge</friendlyName><x>");
        xml.push_str(&"a".repeat(MAX_BODY));
        xml.push_str(r#"</x><serviceList><service><serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType><controlURL>/ctl</controlURL></service></serviceList></device></root>"#);
        let started = std::time::Instant::now();
        let r = parse_description("http://10.0.0.2:8200/d.xml", &xml);
        assert!(
            matches!(r, Err(NetworkError::NotFound(_))),
            "a service past the body cap is not read: {r:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{started:?}");
    }

    #[test]
    fn a_truncated_description_is_not_a_server() {
        for xml in [
            "<root><device><friendlyName>Half</friendlyName>",
            "<root><device><serviceList><service><serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>",
        ] {
            assert!(
                matches!(
                    parse_description("http://10.0.0.2:8200/d.xml", xml),
                    Err(NetworkError::NotFound(_))
                ),
                "{xml:?}"
            );
        }
        assert!(
            parse_description("http://10.0.0.2:8200/d.xml", "not XML at all").is_err(),
            "a body that is not a device description"
        );
    }

    #[test]
    fn a_truncated_browse_answer_is_not_a_listing() {
        let xml = "<s:Envelope><s:Body><u:Browse";
        assert!(matches!(
            parse_browse_response(xml),
            Err(NetworkError::Unreachable(_))
        ));
    }

    #[test]
    fn items_without_a_res_element_are_not_playable() {
        let xml = r#"<DIDL-Lite>
<item id="1"><dc:title>No file</dc:title><upnp:class>object.item.videoItem</upnp:class></item>
<item id="2"><dc:title>Empty res</dc:title><upnp:class>object.item.videoItem</upnp:class><res protocolInfo="http-get:*:video/mp4:*"></res></item>
<item id="3"><dc:title>Odd protocol</dc:title><upnp:class>object.item.videoItem</upnp:class><res protocolInfo="rtsp-rtp-udp:*:video/mpeg:*">http://10.0.0.2:8200/b.mpg</res></item>
</DIDL-Lite>"#;
        let e = parse_didl(xml, &server()).unwrap();
        assert_eq!(e.len(), 3);
        for entry in &e {
            assert!(entry.url.is_none() && !entry.playable(), "{entry:?}");
            assert_eq!(entry.kind, Some("video"));
        }
    }

    #[test]
    fn file_urls_with_other_schemes_are_dropped() {
        let mut xml = String::from("<DIDL-Lite>");
        for url in [
            "ftp://10.0.0.2/a.mkv",
            "file:///etc/passwd",
            "smb://10.0.0.2/share/a.mkv",
            "rtsp://10.0.0.2/a.mkv",
            "javascript:alert(1)",
            "data:video/mp4;base64,AAAA",
        ] {
            xml.push_str(&format!(
                r#"<item id="{url}"><dc:title>Other</dc:title><upnp:class>object.item.videoItem</upnp:class><res>{url}</res></item>"#
            ));
        }
        xml.push_str(
            r#"<item id="ok"><dc:title>HTTP</dc:title><upnp:class>object.item.videoItem</upnp:class><res>https://10.0.0.2:8200/a.mkv</res></item></DIDL-Lite>"#,
        );
        let e = parse_didl(&xml, &server()).unwrap();
        assert_eq!(e.len(), 7);
        assert!(
            e[..6].iter().all(|x| x.url.is_none() && !x.playable()),
            "{e:?}"
        );
        assert_eq!(e[6].url.as_deref(), Some("https://10.0.0.2:8200/a.mkv"));
    }

    #[test]
    fn entity_references_in_titles() {
        let xml = r#"<DIDL-Lite>
<item id="1"><dc:title>Tom &amp; Jerry&#32;II</dc:title></item>
<item id="2"><dc:title>A&bogus;B</dc:title></item>
<item id="3"><dc:title>a&#0;b</dc:title></item>
<item id="4"><dc:title>Rock &lt; Roll &apos;n&apos; &quot;Roll&quot;</dc:title></item>
</DIDL-Lite>"#;
        let e = parse_didl(xml, &server()).unwrap();
        assert_eq!(
            e.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
            [
                "Tom & Jerry II",
                "A&bogus;B",
                "a&#0;b",
                "Rock < Roll 'n' \"Roll\""
            ]
        );
    }

    #[test]
    fn a_title_that_is_not_utf8_is_read_lossily() {
        let mut xml = b"<DIDL-Lite><item id=\"1\"><dc:title>Harbour".to_vec();
        xml.push(0xff);
        xml.extend_from_slice(b"Lights</dc:title></item></DIDL-Lite>");
        let e = parse_didl(&String::from_utf8_lossy(&xml), &server()).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].title, "Harbour\u{fffd}Lights");
    }
}
