//! HTTPS for LocalAPI.
//!
//! LocalAPI answers HTTPS and plain HTTP on the same port: a connection that opens with a TLS
//! handshake gets TLS, anything else gets plain HTTP. The certificate comes from a small
//! certificate authority made on this computer the first time it is needed (kept next to the
//! settings, in `tls/`). That authority is limited by name constraints to `localhost`, this
//! computer's name, private network names and private addresses, so even a copied key could
//! not vouch for a public website. You can also give LocalAPI your own certificate and key.

use crate::config::Config;
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa,
    KeyPair, KeyUsagePurpose, NameConstraints,
};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};

/// The certificate authority to trust (safe to share: it holds no key).
pub const CA_FILE: &str = "localapi-ca.pem";
const CA_KEY_FILE: &str = "localapi-ca.key";
const CERT_FILE: &str = "localapi.pem";
const KEY_FILE: &str = "localapi.key";
const META_FILE: &str = "certificates.json";
/// The server certificate is valid for 397 days and is renewed after 300.
const LEAF_DAYS: i64 = 397;
const RENEW_AFTER_SECS: u64 = 300 * 86_400;
const CA_DAYS: i64 = 3650;

/// Names a local authority may vouch for, besides this computer's own name.
const PERMITTED_DNS: &[&str] = &["localhost", "local", "lan", "home.arpa", "internal", "ts.net"];
/// Loopback, private networks, Tailscale's 100.64/10 and private IPv6.
const PERMITTED_IP: &[&str] = &[
    "127.0.0.0/8",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "100.64.0.0/10",
    "::1/128",
    "fc00::/7",
];

/// Where LocalAPI keeps its certificates: `LOCALAPI_TLS_DIR`, else `tls/` beside the settings.
pub fn default_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LOCALAPI_TLS_DIR") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    Config::path().parent().map(|p| p.join("tls")).unwrap_or_else(|| PathBuf::from("tls"))
}

/// ring keeps the build free of extra tools on Windows (the post-quantum provider needs them).
#[allow(deprecated)]
pub fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Meta {
    ca_permits: Vec<String>,
    leaf_names: Vec<String>,
    leaf_made: u64,
}

/// What the windows show about HTTPS.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct HttpsInfo {
    /// The local certificate authority to trust; None with your own certificate.
    pub ca_file: Option<String>,
    pub cert_file: String,
    pub names: Vec<String>,
}

/// Add LocalAPI's certificate authority to this Windows user's trusted list. Windows shows its
/// own confirmation first. Only ever run when the person asks for it.
pub fn trust_on_this_pc(ca_file: &Path) -> Result<String, String> {
    if !cfg!(windows) {
        return Err(format!(
            "Add {} to your system's trusted certificates (on a Mac: Keychain Access, System keychain).",
            ca_file.display()
        ));
    }
    let out = std::process::Command::new("certutil")
        .args(["-user", "-addstore", "Root"])
        .arg(ca_file)
        .output()
        .map_err(|e| format!("Could not start certutil: {e}"))?;
    if out.status.success() {
        Ok("Certificate trusted for your Windows account. Restart open browsers to pick it up.".into())
    } else {
        let msg = String::from_utf8_lossy(&out.stdout).trim().lines().last().unwrap_or("").to_string();
        Err(if msg.is_empty() { "Windows did not add the certificate (it may have been cancelled).".into() } else { msg })
    }
}

pub struct Tls {
    pub server: Arc<rustls::ServerConfig>,
    /// The local certificate authority to trust; none when you gave your own certificate.
    pub ca_file: Option<PathBuf>,
    pub cert_file: PathBuf,
    /// The names and addresses the certificate covers (local certificate only).
    pub names: Vec<String>,
}

impl Tls {
    pub fn info(&self) -> HttpsInfo {
        HttpsInfo {
            ca_file: self.ca_file.as_ref().map(|p| p.display().to_string()),
            cert_file: self.cert_file.display().to_string(),
            names: self.names.clone(),
        }
    }

    /// Your own certificate when the settings name one, else the local one.
    pub fn load(cfg: &Config) -> Result<Tls, String> {
        let (c, k) = (cfg.tls_cert_file.trim(), cfg.tls_key_file.trim());
        if !c.is_empty() || !k.is_empty() {
            if c.is_empty() || k.is_empty() {
                return Err("Give both a certificate file and its key file".into());
            }
            return Self::from_files(Path::new(c), Path::new(k));
        }
        Self::local(&default_dir(), &wanted_names(&cfg.host))
    }

    pub fn from_files(cert: &Path, key: &Path) -> Result<Tls, String> {
        let chain = read_certs(cert)?;
        let key = PrivateKeyDer::from_pem_file(key).map_err(|e| format!("Could not read the key {}: {e}", key.display()))?;
        Ok(Tls { server: server_config(chain, key)?, ca_file: None, cert_file: cert.to_path_buf(), names: vec![] })
    }

    /// The local certificate for `names`, made (or renewed) in `dir` when needed.
    pub fn local(dir: &Path, names: &[String]) -> Result<Tls, String> {
        static LOCK: Mutex<()> = Mutex::new(());
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let io = |what: &str, e: io::Error| format!("Could not {what} in {}: {e}", dir.display());
        let gen = |e: rcgen::Error| format!("Could not make a certificate: {e}");
        std::fs::create_dir_all(dir).map_err(|e| io("make the certificate folder", e))?;
        let meta_path = dir.join(META_FILE);
        let mut meta: Meta =
            std::fs::read_to_string(&meta_path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let (ca_path, ca_key_path) = (dir.join(CA_FILE), dir.join(CA_KEY_FILE));
        let old_key = std::fs::read_to_string(&ca_key_path).ok().filter(|_| ca_path.exists() && !meta.ca_permits.is_empty());
        let (ca_key, new_ca) = match old_key.and_then(|k| KeyPair::from_pem(&k).ok()) {
            Some(k) => (k, false),
            None => (KeyPair::generate().map_err(gen)?, true),
        };
        if new_ca {
            meta.ca_permits = permits_for(names);
        }
        // Signing only needs the authority's name and key, so it is rebuilt rather than parsed.
        let ca_cert = ca_params(&meta.ca_permits)?.self_signed(&ca_key).map_err(gen)?;
        if new_ca {
            write_private(&ca_key_path, &ca_key.serialize_pem()).map_err(|e| io("save the certificate key", e))?;
            std::fs::write(&ca_path, ca_cert.pem()).map_err(|e| io("save the certificate", e))?;
        }
        let leaf_names: Vec<String> = names.iter().filter(|n| permitted(n, &meta.ca_permits)).cloned().collect();
        let (cert_path, key_path) = (dir.join(CERT_FILE), dir.join(KEY_FILE));
        let now = unix_now();
        let fresh = !new_ca
            && meta.leaf_names == leaf_names
            && now.saturating_sub(meta.leaf_made) < RENEW_AFTER_SECS
            && cert_path.exists()
            && key_path.exists();
        if !fresh {
            let key = KeyPair::generate().map_err(gen)?;
            let mut p = CertificateParams::new(leaf_names.clone()).map_err(gen)?;
            p.distinguished_name = DistinguishedName::new();
            p.distinguished_name.push(DnType::CommonName, "LocalAPI");
            p.is_ca = IsCa::ExplicitNoCa;
            p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
            p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
            let t = time::OffsetDateTime::now_utc();
            p.not_before = t - time::Duration::days(1);
            p.not_after = t + time::Duration::days(LEAF_DAYS);
            let cert = p.signed_by(&key, &ca_cert, &ca_key).map_err(gen)?;
            write_private(&key_path, &key.serialize_pem()).map_err(|e| io("save the certificate key", e))?;
            std::fs::write(&cert_path, cert.pem()).map_err(|e| io("save the certificate", e))?;
            meta.leaf_names = leaf_names.clone();
            meta.leaf_made = now;
        }
        if new_ca || !fresh {
            let _ = std::fs::write(&meta_path, serde_json::to_string_pretty(&meta).unwrap_or_default());
        }
        let chain = read_certs(&cert_path)?;
        let key = PrivateKeyDer::from_pem_file(&key_path).map_err(|e| format!("Could not read the certificate key: {e}"))?;
        for c in read_certs(&ca_path)? {
            trust(c);
        }
        Ok(Tls { server: server_config(chain, key)?, ca_file: Some(ca_path), cert_file: cert_path, names: leaf_names })
    }
}

fn read_certs(path: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    let certs: Vec<_> = CertificateDer::pem_file_iter(path)
        .map_err(|e| format!("Could not read the certificate {}: {e}", path.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("Could not read the certificate {}: {e}", path.display()))?;
    if certs.is_empty() {
        return Err(format!("No certificate in {}", path.display()));
    }
    Ok(certs)
}

fn server_config(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Result<Arc<rustls::ServerConfig>, String> {
    let mut c = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|e| format!("The certificate and key don't work together: {e}"))?;
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(c))
}

fn ca_params(permits: &[String]) -> Result<CertificateParams, String> {
    let mut p = CertificateParams::default();
    p.distinguished_name = DistinguishedName::new();
    p.distinguished_name.push(DnType::CommonName, "LocalAPI local certificate authority");
    p.distinguished_name.push(DnType::OrganizationName, "LocalAPI (this computer only)");
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    let mut permitted_subtrees = vec![];
    for n in permits {
        if n.contains('/') {
            let c = CidrSubnet::from_str(n).map_err(|_| format!("Bad address range {n}"))?;
            permitted_subtrees.push(GeneralSubtree::IpAddress(c));
        } else {
            permitted_subtrees.push(GeneralSubtree::DnsName(n.clone()));
        }
    }
    p.name_constraints = Some(NameConstraints { permitted_subtrees, excluded_subtrees: vec![] });
    let t = time::OffsetDateTime::now_utc();
    p.not_before = t - time::Duration::days(1);
    p.not_after = t + time::Duration::days(CA_DAYS);
    Ok(p)
}

/// What a new local authority may vouch for: the fixed private list plus this computer's names.
fn permits_for(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = PERMITTED_DNS.iter().chain(PERMITTED_IP).map(|s| s.to_string()).collect();
    for n in names {
        if n.parse::<IpAddr>().is_err() && !permitted(n, &out) {
            out.push(n.clone());
        }
    }
    out
}

/// Whether `name` (a DNS name or an address) falls inside one of `permits`.
pub fn permitted(name: &str, permits: &[String]) -> bool {
    if let Ok(ip) = name.parse::<IpAddr>() {
        return permits.iter().any(|p| in_range(ip, p));
    }
    let n = name.to_ascii_lowercase();
    permits.iter().filter(|p| !p.contains('/')).any(|p| {
        let p = p.to_ascii_lowercase();
        n == p || n.ends_with(&format!(".{p}"))
    })
}

fn in_range(ip: IpAddr, range: &str) -> bool {
    let Some((net, bits)) = range.split_once('/') else { return false };
    let (Ok(net), Ok(bits)) = (net.parse::<IpAddr>(), bits.parse::<u32>()) else { return false };
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(b)) if bits <= 32 => {
            let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
            u32::from(a) & mask == u32::from(b) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(b)) if bits <= 128 => {
            let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
            u128::from(a) & mask == u128::from(b) & mask
        }
        _ => false,
    }
}

/// The names the local certificate should cover for a server listening on `host`.
pub fn wanted_names(host: &str) -> Vec<String> {
    let mut v: Vec<String> = vec!["localhost".into(), "127.0.0.1".into(), "::1".into()];
    if let Some(h) = computer_name() {
        v.push(h);
    }
    let h = host.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if h == "0.0.0.0" || h == "::" {
        if let Some(ip) = local_ip() {
            v.push(ip.to_string());
        }
    } else if !h.is_empty() {
        v.push(h);
    }
    let mut out: Vec<String> = vec![];
    for n in v {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

fn computer_name() -> Option<String> {
    let n = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).ok()?;
    let n = n.trim().to_ascii_lowercase();
    let ok = !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') && !n.starts_with('-');
    ok.then_some(n)
}

/// This computer's address on its network (no packet is sent).
fn local_ip() -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.254.254.254:1").ok()?;
    Some(s.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified())
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)?.write_all(text.as_bytes())
}

// ---------------------------------------------------------------- client trust

fn extra_roots() -> &'static Mutex<Vec<CertificateDer<'static>>> {
    static R: OnceLock<Mutex<Vec<CertificateDer<'static>>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(vec![]))
}

/// Let LocalAPI's own client trust this authority too (on top of the public ones).
pub fn trust(cert: CertificateDer<'static>) {
    let mut r = extra_roots().lock().unwrap_or_else(|e| e.into_inner());
    if !r.contains(&cert) {
        r.push(cert);
    }
}

pub fn client_config() -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for c in extra_roots().lock().unwrap_or_else(|e| e.into_inner()).iter() {
        let _ = roots.add(c.clone());
    }
    let mut c = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(c)
}

/// Open TLS to `host` over an already connected socket.
pub fn connect(host: &str, tcp: TcpStream) -> Result<impl Read + Write, String> {
    let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let name = ServerName::try_from(host.clone()).map_err(|_| format!("Not a valid server name: {host}"))?;
    let conn = rustls::ClientConnection::new(client_config(), name).map_err(|e| e.to_string())?;
    Ok(EofIsEnd(rustls::StreamOwned::new(conn, tcp)))
}

/// Servers often hang up without saying goodbye in TLS; treat that as the end of the body.
struct EofIsEnd<S>(S);

impl<S: Read> Read for EofIsEnd<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
            r => r,
        }
    }
}

impl<S: Write> Write for EofIsEnd<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

// ---------------------------------------------------------------- server connections

/// One accepted connection: plain HTTP or HTTPS.
pub enum Conn {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ServerConnection, TcpStream>>),
}

impl Conn {
    /// Look at the first byte: a TLS handshake starts with 0x16, which no HTTP method does.
    pub fn accept(tcp: TcpStream, tls: Option<&Tls>) -> io::Result<Conn> {
        if let Some(t) = tls {
            let mut b = [0u8; 1];
            if tcp.peek(&mut b)? == 1 && b[0] == 0x16 {
                let c = rustls::ServerConnection::new(t.server.clone()).map_err(io::Error::other)?;
                return Ok(Conn::Tls(Box::new(rustls::StreamOwned::new(c, tcp))));
            }
        }
        Ok(Conn::Plain(tcp))
    }

    pub fn is_tls(&self) -> bool {
        matches!(self, Conn::Tls(_))
    }

    pub fn tcp(&self) -> &TcpStream {
        match self {
            Conn::Plain(s) => s,
            Conn::Tls(s) => &s.sock,
        }
    }

    /// Say goodbye properly (TLS close_notify), then close the socket for real.
    pub fn close(&mut self) {
        if let Conn::Tls(s) = self {
            s.conn.send_close_notify();
            let _ = s.flush();
        }
        let _ = self.tcp().shutdown(std::net::Shutdown::Both);
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(buf),
            Conn::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(buf),
            Conn::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(s) => s.flush(),
        }
    }
}
