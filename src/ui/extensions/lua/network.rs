use super::*;
use std::{
    io::Read,
    net::{IpAddr, ToSocketAddrs},
    sync::{atomic::AtomicBool, mpsc},
};
use ureq::unversioned::{
    resolver::{ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};
use url::Url;

fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => {
            !(a.is_loopback()
                || a.is_private()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_multicast()
                || a.is_broadcast()
                || a.octets()[0] == 0
                || (a.octets()[0] == 100 && (64..128).contains(&a.octets()[1])))
        }
        IpAddr::V6(a) => {
            !(a.is_loopback()
                || a.is_unique_local()
                || a.is_unicast_link_local()
                || a.is_unspecified()
                || a.is_multicast())
        }
    }
}
pub(super) fn validate(url: &Url, github: bool) -> Result<()> {
    let valid = match url.host() {
        Some(url::Host::Domain(d)) => {
            let d = d.trim_end_matches('.');
            !d.is_empty()
                && d != "localhost"
                && !d.ends_with(".localhost")
                && !d.ends_with(".local")
        }
        Some(url::Host::Ipv4(ip)) => public(ip.into()),
        Some(url::Host::Ipv6(ip)) => public(ip.into()),
        None => false,
    };
    if !valid
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || github
            && (url.port().is_some()
                || !matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "raw.githubusercontent.com"
                            | "objects.githubusercontent.com"
                            | "release-assets.githubusercontent.com"
                    )
                ))
    {
        return Err("unsafe download URL".into());
    }
    Ok(())
}
pub(super) fn redirect(first: &Url, next: &Url, github: bool) -> Result<()> {
    validate(next, github)?;
    if !github && first.host_str() != next.host_str() {
        return Err("cross-host registry redirect".into());
    }
    Ok(())
}
// Return only the checked addresses to the connector. A second DNS lookup would allow rebinding.
#[derive(Debug)]
struct PublicResolver;
impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        _: &ureq::config::Config,
        _: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let host = uri
            .host()
            .ok_or(ureq::Error::HostNotFound)?
            .trim_matches(['[', ']']);
        let mut out = self.empty();
        for addr in (host, uri.port_u16().unwrap_or(443)).to_socket_addrs()? {
            if !public(addr.ip()) {
                return Err(ureq::Error::HostNotFound);
            }
            if out.len() < 16 {
                out.push(addr)
            }
        }
        if out.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(out)
    }
}
pub(super) struct Client<'a> {
    agent: ureq::Agent,
    cancel: &'a AtomicBool,
}
impl<'a> Client<'a> {
    pub fn new(cancel: &'a AtomicBool) -> Self {
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(15)))
            .build();
        Self {
            agent: ureq::Agent::with_parts(config, DefaultConnector::default(), PublicResolver),
            cancel,
        }
    }
    pub fn get(
        &self,
        raw: &str,
        github: bool,
        etag: Option<&str>,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let first = Url::parse(raw)?;
        let mut url = first.clone();
        for _ in 0..5 {
            if self.cancel.load(Ordering::Acquire) {
                return Err("Cancelled".into());
            }
            redirect(&first, &url, github)?;
            let mut req = self.agent.get(url.as_str());
            if let Some(tag) = etag {
                req = req.header("If-None-Match", tag)
            }
            let res = req.call()?;
            match res.status().as_u16() {
                200 | 304 | 404 => return Ok(res),
                301 | 302 | 303 | 307 | 308 => {
                    url = url.join(
                        res.headers()
                            .get("location")
                            .ok_or("missing redirect")?
                            .to_str()?,
                    )?
                }
                status => return Err(format!("HTTP {status}").into()),
            }
        }
        Err("redirect limit".into())
    }
    pub fn fetch(&self, raw: &str, limit: u64) -> Result<Option<String>> {
        let res = self.get(raw, true, None)?;
        if res.status() == 404 {
            return Ok(None);
        }
        if res.status() != 200 {
            return Err("unexpected response".into());
        }
        let mut raw = String::new();
        res.into_body()
            .into_reader()
            .take(limit + 1)
            .read_to_string(&mut raw)?;
        if raw.len() as u64 > limit {
            return Err("response exceeds size limit".into());
        }
        Ok(Some(raw))
    }
    pub fn required(&self, url: &str, limit: u64) -> Result<String> {
        self.fetch(url, limit)?
            .ok_or_else(|| "missing release file".into())
    }
}
pub(super) struct NetJob<T> {
    rx: mpsc::Receiver<T>,
    pub cancel: Arc<AtomicBool>,
}
impl<T: Send + 'static> NetJob<T> {
    pub fn new(f: impl FnOnce(&AtomicBool) -> T + Send + 'static) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let token = cancel.clone();
        std::thread::Builder::new()
            .name("viro-registry".into())
            .spawn(move || {
                let _ = tx.send(f(&token));
            })?;
        Ok(Self { rx, cancel })
    }
    pub fn poll(&self, ctx: &Context) -> Option<T>
    where
        T: Default,
    {
        match self.rx.try_recv() {
            Ok(v) => Some(v),
            Err(mpsc::TryRecvError::Disconnected) => Some(T::default()),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
                None
            }
        }
    }
}
impl<T> Drop for NetJob<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}
