//! A small HTTP/1.1 server and client on std sockets, with HTTPS through rustls.
//! Enough for JSON APIs and server-sent events, with no async runtime.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const MAX_BODY: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub peer_loopback: bool,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }

    pub fn json(&self) -> Result<serde_json::Value, String> {
        if self.body.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_slice(&self.body).map_err(|e| format!("Body is not valid JSON: {e}"))
    }

    /// Token sent as `Authorization: Bearer`, `x-api-key` or `x-admin-token`.
    pub fn bearer(&self) -> Option<String> {
        if let Some(a) = self.header("authorization") {
            let a = a.trim();
            if let Some(t) = a.strip_prefix("Bearer ").or_else(|| a.strip_prefix("bearer ")) {
                return Some(t.trim().to_string());
            }
        }
        self.header("x-api-key").map(|s| s.trim().to_string())
    }
}

pub fn read_request<R: BufRead>(stream: &mut R, peer_loopback: bool) -> io::Result<Option<Request>> {
    let mut line = String::new();
    if stream.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.trim_end().splitn(3, ' ');
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    if method.is_empty() {
        return Ok(None);
    }
    let mut headers = vec![];
    loop {
        let mut h = String::new();
        if stream.read_line(&mut h)? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
        if headers.len() > 200 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "too many headers"));
        }
    }
    let len: usize = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let chunked = headers
        .iter()
        .any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"));
    let body = if chunked {
        read_chunked(stream)?
    } else {
        if len > MAX_BODY {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
        }
        let mut b = vec![0u8; len];
        stream.read_exact(&mut b)?;
        b
    };
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target, String::new()),
    };
    // A request forwarded by Tailscale (or any proxy) on this computer comes from another device.
    let forwarded = headers.iter().any(|(k, _)| {
        let k = k.to_ascii_lowercase();
        k == "x-forwarded-for" || k == "forwarded" || k.starts_with("tailscale-")
    });
    let peer_loopback = peer_loopback && !forwarded;
    Ok(Some(Request { method, path, query, headers, body, peer_loopback }))
}

fn read_chunked<R: BufRead>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut out = vec![];
    loop {
        let mut size_line = String::new();
        if r.read_line(&mut size_line)? == 0 {
            break;
        }
        let size = usize::from_str_radix(size_line.trim().split(';').next().unwrap_or("0"), 16)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk"))?;
        if size == 0 {
            let mut end = String::new();
            let _ = r.read_line(&mut end);
            break;
        }
        if out.len() + size > MAX_BODY {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
        }
        let mut buf = vec![0u8; size];
        r.read_exact(&mut buf)?;
        out.extend_from_slice(&buf);
        let mut crlf = String::new();
        r.read_line(&mut crlf)?;
    }
    Ok(out)
}

pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

impl Response {
    pub fn json(status: u16, v: &serde_json::Value) -> Response {
        Response {
            status,
            content_type: "application/json".into(),
            body: serde_json::to_vec(v).unwrap_or_default(),
            headers: vec![],
        }
    }
    pub fn text(status: u16, ctype: &str, body: impl Into<Vec<u8>>) -> Response {
        Response { status, content_type: ctype.into(), body: body.into(), headers: vec![] }
    }
}

pub fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "OK",
    }
}

const CORS: &str = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\n";

pub fn write_response(w: &mut impl Write, r: &Response) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n{CORS}",
        r.status,
        status_text(r.status),
        r.content_type,
        r.body.len()
    );
    for (k, v) in &r.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    w.write_all(head.as_bytes())?;
    w.write_all(&r.body)?;
    w.flush()
}

/// Server-sent events writer (the connection closes when it is dropped).
pub struct Sse<'a> {
    w: &'a mut (dyn Write + Send),
    pub broken: bool,
}

impl<'a> Sse<'a> {
    pub fn start(w: &'a mut (dyn Write + Send)) -> io::Result<Sse<'a>> {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n{CORS}\r\n"
        );
        w.write_all(head.as_bytes())?;
        w.flush()?;
        Ok(Sse { w, broken: false })
    }

    pub fn send(&mut self, event: Option<&str>, data: &str) {
        if self.broken {
            return;
        }
        let mut s = String::new();
        if let Some(e) = event {
            s.push_str("event: ");
            s.push_str(e);
            s.push('\n');
        }
        for l in data.split('\n') {
            s.push_str("data: ");
            s.push_str(l);
            s.push('\n');
        }
        s.push('\n');
        if self.w.write_all(s.as_bytes()).and_then(|_| self.w.flush()).is_err() {
            self.broken = true;
        }
    }

    pub fn json(&mut self, event: Option<&str>, v: &serde_json::Value) {
        self.send(event, &v.to_string());
    }
}

// ---------------------------------------------------------------- client

pub struct ClientResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl ClientResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
    pub fn json(&self) -> Result<serde_json::Value, String> {
        serde_json::from_slice(&self.body).map_err(|e| format!("{e}: {}", self.text()))
    }
}

/// Split `http://host:port/path` or `https://...` into (host:port, path).
pub fn split_url(url: &str) -> Result<(String, String), String> {
    let (_, hostport, path) = parse_url(url)?;
    Ok((hostport, path))
}

/// (uses TLS, host:port, path) for an http:// or https:// address.
pub fn parse_url(url: &str) -> Result<(bool, String, String), String> {
    let (tls, rest) = if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        return Err(format!("Only http:// and https:// addresses are supported here: {url}"));
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let has_port = match hostport.rfind(']') {
        Some(i) => hostport[i..].contains(':'),
        None => hostport.contains(':'),
    };
    let hostport = if has_port { hostport.to_string() } else { format!("{hostport}:{}", if tls { 443 } else { 80 }) };
    Ok((tls, hostport, path.to_string()))
}

fn host_only(hostport: &str) -> &str {
    match hostport.rfind(':') {
        Some(i) if !hostport[i..].contains(']') => &hostport[..i],
        _ => hostport,
    }
}

pub fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<ClientResponse, String> {
    let (tls, hostport, path) = parse_url(url)?;
    let addrs: Vec<_> = std::net::ToSocketAddrs::to_socket_addrs(&hostport)
        .map_err(|e| e.to_string())?
        .collect();
    // `localhost` may resolve to ::1 and 127.0.0.1; use the first that answers.
    let mut last = String::from("Address not found");
    let mut conn = None;
    for addr in &addrs {
        match TcpStream::connect_timeout(addr, Duration::from_secs(5)) {
            Ok(s) => {
                conn = Some(s);
                break;
            }
            Err(e) => last = e.to_string(),
        }
    }
    let s = conn.ok_or(last)?;
    s.set_read_timeout(Some(timeout)).ok();
    s.set_write_timeout(Some(timeout)).ok();
    let mut s: Box<dyn ReadWrite> = if tls { Box::new(crate::tls::connect(host_only(&hostport), s)?) } else { Box::new(s) };
    let body = body.unwrap_or(&[]);
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {hostport}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    s.write_all(body).map_err(|e| e.to_string())?;
    s.flush().map_err(|e| e.to_string())?;
    let mut r = BufReader::new(s);
    read_response(&mut r)
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

pub fn read_response<R: BufRead>(r: &mut R) -> Result<ClientResponse, String> {
    let mut status_line = String::new();
    r.read_line(&mut status_line).map_err(|e| e.to_string())?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("Bad response: {status_line:?}"))?;
    let mut headers = vec![];
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let chunked = headers
        .iter()
        .any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"));
    let len: Option<usize> = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse().ok());
    let body = if chunked {
        read_chunked(r).map_err(|e| e.to_string())?
    } else if let Some(n) = len {
        let mut b = vec![0u8; n];
        r.read_exact(&mut b).map_err(|e| e.to_string())?;
        b
    } else {
        let mut b = vec![];
        r.read_to_end(&mut b).map_err(|e| e.to_string())?;
        b
    };
    Ok(ClientResponse { status, headers, body })
}

pub fn post_json(url: &str, headers: &[(&str, &str)], v: &serde_json::Value, timeout: Duration) -> Result<ClientResponse, String> {
    let mut h: Vec<(&str, &str)> = vec![("Content-Type", "application/json")];
    h.extend_from_slice(headers);
    request("POST", url, &h, Some(&serde_json::to_vec(v).unwrap_or_default()), timeout)
}

pub fn get(url: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<ClientResponse, String> {
    request("GET", url, headers, None, timeout)
}

/// Parse a server-sent events body into (event, data) pairs.
pub fn parse_sse(body: &str) -> Vec<(Option<String>, String)> {
    let mut out = vec![];
    let mut ev: Option<String> = None;
    let mut data: Vec<String> = vec![];
    for line in body.lines() {
        if line.is_empty() {
            if !data.is_empty() || ev.is_some() {
                out.push((ev.take(), data.join("\n")));
                data.clear();
            }
        } else if let Some(e) = line.strip_prefix("event:") {
            ev = Some(e.trim().to_string());
        } else if let Some(d) = line.strip_prefix("data:") {
            data.push(d.strip_prefix(' ').unwrap_or(d).to_string());
        }
    }
    if !data.is_empty() {
        out.push((ev, data.join("\n")));
    }
    out
}
