//! Intersect a concrete client construction with one selected Envoy v3
//! RouteConfiguration and the effective Express registration chain. There is
//! no implicit DNS lookup, longest-prefix sort or fallback to another cluster.
use super::{Error, Id, Request, Result, express::{Dispatch, Incoming, Outcome, Service}};
use crate::production::s08::trace::{Access, Frame, Location, Side, Trace};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

pub mod incremental;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    name: String,
    #[serde(alias="virtualHosts")]
    virtual_hosts: Vec<VirtualHost>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VirtualHost {
    name: String,
    domains: Vec<String>,
    routes: Vec<Route>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    #[serde(rename="name")]
    _name: Option<String>,
    #[serde(rename="match")]
    matcher: Matcher,
    route: Action,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Matcher {
    prefix: Option<String>,
    path: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    cluster: String,
    #[serde(alias="prefixRewrite")]
    prefix_rewrite: Option<String>,
}

impl Route {
    fn rewrite(&self, path: &str) -> Result<Option<String>> {
        let matched = match (&self.matcher.path, &self.matcher.prefix) {
            (Some(p), None) if p == path => p.len(),
            (None, Some(p)) if path.starts_with(p.as_str()) => p.len(),
            _ => return Ok(None),
        };
        let after = match &self.route.prefix_rewrite {
            Some(prefix) => format!("{prefix}{}", &path[matched..]),
            None => path.to_owned(),
        };
        if !literal(&after) { return Err(Error::Unsupported); }
        Ok(Some(after))
    }
}

/// One independently selected upstream per cluster in this discovery
/// snapshot. Unresolved load balancing must not be broken by input order.
pub struct Upstream<'a> {
    pub cluster: String,
    pub host: String,
    pub port: u16,
    pub service: &'a Service,
}

// Envoy v3 ClusterLoadAssignment. This direct path accepts exactly one
// eligible endpoint. Policies and multi-host selections need a host witness.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    #[serde(alias="clusterName")]
    cluster_name: String,
    endpoints: Vec<Locality>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Locality {
    #[serde(alias="lbEndpoints")]
    lb_endpoints: Vec<Endpoint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    endpoint: Socket,
    #[serde(alias="healthStatus")]
    health_status: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Socket { address: Network }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Network {
    #[serde(alias="socketAddress")]
    socket_address: Address,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Address {
    address: std::net::IpAddr,
    #[serde(alias="portValue")]
    port_value: u16,
    protocol: Option<String>,
}

/// Host-pinned association of listener, route object and endpoint selection.
/// The origin includes the scheme and explicit non-default port, if any.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Listener {
    pub deployment: Id,
    pub discovery: Id,
    pub origin: String,
    pub routes: Id,
}

pub struct Gateway<'a> {
    listener: Listener,
    config: Config,
    domains: BTreeMap<String, usize>,
    backends: BTreeMap<String, Upstream<'a>>,
}

/// Bind the deployment-specific choice and source path, not just the path
/// string. This is also the key used for associating an observed exchange.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Path {
    pub listener: Listener,
    pub client: Id,
    pub environment: Id,
    pub send: Range<usize>,
    pub method: String,
    pub url: String,
    pub virtual_host: String,
    pub route_index: usize,
    pub cluster: String,
    pub upstream_host: String,
    pub port: u16,
    pub server: Id,
    pub framework: Id,
    /// Only headers actually compared by this dispatch enter the binding.
    /// Keep values out of the route description.
    pub compared_headers: BTreeMap<String, Option<Id>>,
    pub before: String,
    pub after: String,
}

pub struct Intersection<'a> {
    pub request: &'a Request,
    pub path: Path,
    pub dispatch: Dispatch<'a>,
}

fn authority(origin: &str) -> Result<String> {
    let (scheme, domain) = origin.split_once("://").ok_or(Error::Invalid)?;
    if !matches!(scheme, "http" | "https") || domain.len() > 260 || domain.is_empty()
        || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b))
    { return Err(Error::Unsupported); }
    let host = if let Some((host, port)) = domain.split_once(':') {
        let n = port.parse::<u16>().map_err(|_| Error::Invalid)?;
        if n == 0 || n.to_string() != port || (scheme == "https" && n == 443)
            || (scheme == "http" && n == 80)
        { return Err(Error::Unsupported); }
        host
    } else { domain };
    if host.split('.').any(|part| part.is_empty() || part.starts_with('-') || part.ends_with('-')) {
        return Err(Error::Invalid);
    }
    Ok(domain.to_ascii_lowercase())
}

fn literal(path: &str) -> bool {
    path.starts_with('/') && !path.contains("//") && path.len() <= 8192
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b))
        && !path.split('/').any(|p| matches!(p, "." | ".."))
}

impl<'a> Gateway<'a> {
    /// Resolve an actual endpoint through the deployment's pinned
    /// (address, port) -> running service inventory, never by route spelling.
    pub fn discover(listener: Listener, routes: &[u8], assignment: &[u8],
        running: &BTreeMap<std::net::SocketAddr, &'a Service>) -> Result<Self> {
        if assignment.len() > 1024*1024 { return Err(Error::Limit); }
        if Id::from(Sha256::digest(assignment)) != listener.discovery { return Err(Error::Digest); }
        let cfg: Assignment = serde_json::from_slice(assignment).map_err(|_| Error::Unsupported)?;
        let [local] = cfg.endpoints.as_slice() else { return Err(Error::Unsupported) };
        let [selected] = local.lb_endpoints.as_slice() else { return Err(Error::Unsupported) };
        let socket = &selected.endpoint.address.socket_address;
        if !matches!(socket.protocol.as_deref(), None | Some("TCP"))
            || !matches!(selected.health_status.as_deref(), None | Some("HEALTHY"))
            || socket.address.is_unspecified() || socket.address.is_multicast()
        { return Err(Error::Unsupported); }
        let key = std::net::SocketAddr::new(socket.address, socket.port_value);
        let service = *running.get(&key).ok_or(Error::Unsupported)?;
        Self::open(listener, routes, vec![Upstream {
            cluster: cfg.cluster_name, host: socket.address.to_string(),
            port: socket.port_value, service,
        }])
    }

    pub fn open(listener: Listener, raw: &[u8], upstreams: Vec<Upstream<'a>>) -> Result<Self> {
        if raw.len() > 2*1024*1024 || upstreams.len() > 4096 { return Err(Error::Limit); }
        if Id::from(Sha256::digest(raw)) != listener.routes { return Err(Error::Digest); }
        authority(&listener.origin)?;
        let config: Config = serde_json::from_slice(raw).map_err(|_| Error::Unsupported)?;
        if config.name.is_empty() { return Err(Error::Invalid); }
        let mut domains = BTreeMap::new();
        let mut names = BTreeSet::new();
        for (i, host) in config.virtual_hosts.iter().enumerate() {
            if host.name.is_empty() || !names.insert(&host.name) || host.domains.is_empty() {
                return Err(Error::Invalid);
            }
            for domain in &host.domains {
                // Reject wildcards rather than fabricate specificity.
                if domain.is_empty() || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b))
                    || domains.insert(domain.to_ascii_lowercase(), i).is_some()
                { return Err(Error::Unsupported); }
            }
            for route in &host.routes {
                let selector = match (&route.matcher.prefix, &route.matcher.path) {
                    (Some(s), None) | (None, Some(s)) => s,
                    _ => return Err(Error::Invalid),
                };
                if !literal(selector) || route.route.cluster.is_empty()
                    || route.route.prefix_rewrite.as_ref().is_some_and(|s| !literal(s))
                { return Err(Error::Unsupported); }
            }
        }
        let mut backends = BTreeMap::new();
        for selected in upstreams {
            if selected.service.deployment != listener.deployment || selected.port != selected.service.port
                || selected.host.trim().is_empty() || selected.cluster.is_empty()
                || backends.insert(selected.cluster.clone(), selected).is_some()
            { return Err(Error::Invalid); }
        }
        Ok(Self { listener, config, domains, backends })
    }

    /// Headers are the host's effective upstream view for this request.
    /// Incomplete inputs may select a route only if no missing key is read.
    pub fn intersect<'b>(&'b self, request: &'b Request, headers: &BTreeMap<String, String>,
        complete: bool) -> Result<Option<Intersection<'b>>> {
        if request.input.deployment != self.listener.deployment { return Ok(None); }
        let url = request.url.resolved.as_deref().ok_or(Error::Unsupported)?;
        let address = super::address(url).ok_or(Error::Unsupported)?;
        let domain = authority(&address.origin)?;
        if domain != authority(&self.listener.origin)?
            || address.origin.split_once("://").map(|v| v.0) != self.listener.origin.split_once("://").map(|v| v.0)
        { return Ok(None); }
        if !literal(&address.path) { return Err(Error::Unsupported); }
        let method = request.method.resolved.as_deref().ok_or(Error::Unsupported)?;
        let method = match method.to_ascii_uppercase().as_str() {
            "GET" | "HEAD" | "DELETE" | "POST" | "PUT" | "OPTIONS" => method.to_ascii_uppercase(),
            "PATCH" if method == "PATCH" => method.to_owned(),
            _ => return Err(Error::Unsupported),
        };
        if matches!(method.as_str(), "GET" | "HEAD") && request.body.is_some() {
            return Err(Error::Unsupported);
        }
        let Some(index) = self.domains.get(&domain) else { return Ok(None) };
        let host = &self.config.virtual_hosts[*index];
        for (route_index, route) in host.routes.iter().enumerate() {
            let Some(after) = route.rewrite(&address.path)? else { continue };
            // Ordered first match. Even an unbound cluster or a handler miss
            // must not expose a later shadowed rule.
            let backend = self.backends.get(&route.route.cluster).ok_or(Error::Unsupported)?;
            let dispatch = backend.service.dispatch(&Incoming {
                method: &method, path: &after, headers, headers_complete: complete,
            })?;
            let mut compared_headers = BTreeMap::new();
            for key in &dispatch.dimensions {
                if let super::express::Dimension::Header(key) = key {
                    let digest = headers.get(*key).map(|v| Id::from(Sha256::digest(v.as_bytes())));
                    compared_headers.insert((*key).to_owned(), digest);
                }
            }
            let path = Path {
                listener: self.listener.clone(), client: request.input.source,
                environment: request.input.environment, send: request.send.clone(), method,
                url: url.to_owned(), virtual_host: host.name.clone(), route_index,
                cluster: backend.cluster.clone(), upstream_host: backend.host.clone(), port: backend.port,
                server: backend.service.source, framework: backend.service.manifest,
                before: address.path, after, compared_headers,
            };
            return Ok(Some(Intersection { request, path, dispatch }));
        }
        Ok(None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction { Request, Response }

/// No correlation by time proximity or body digest alone. The independent
/// collector must bind both codec invocations to this run and exchange.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    pub encode: Frame,
    pub decode: Frame,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    pub run: Id,
    pub transaction: Id,
    pub path: Path,
    pub handler: Range<usize>,
    pub request: Option<Pair>,
    pub response: Option<Pair>,
}

pub struct Capture {
    object: Id,
    exchange: Exchange,
}

impl Capture {
    pub fn open(raw: &[u8], approved: Id) -> Result<Self> {
        if raw.len() > 1024*1024 { return Err(Error::Limit); }
        if Id::from(Sha256::digest(raw)) != approved { return Err(Error::Digest); }
        let exchange: Exchange = serde_json::from_slice(raw).map_err(|_| Error::Invalid)?;
        let mut ids = BTreeSet::new();
        for pair in exchange.request.iter().chain(exchange.response.iter()) {
            if pair.encode.side != Side::Encode || pair.decode.side != Side::Decode
                || pair.encode.object != pair.decode.object
                || !ids.insert(pair.encode.invocation) || !ids.insert(pair.decode.invocation)
            { return Err(Error::Invalid); }
        }
        if ids.is_empty() { return Err(Error::Invalid); }
        Ok(Self { object: approved, exchange })
    }
}

#[derive(Debug)]
pub struct Transfer<'a> {
    pub evidence: Id,
    pub run: Id,
    pub transaction: Id,
    pub direction: Direction,
    pub scope: &'a str,
    pub declaration: &'a str,
    pub number: u32,
    pub bytes: Range<usize>,
    pub origin: Id,
    pub writer: Id,
    pub reader: Id,
    pub consumer: Id,
}

impl Intersection<'_> {
    /// A rejection, middleware fallback or dispatch miss is diagnostic only.
    pub fn handler(&self) -> Option<(&str, Range<usize>)> {
        match &self.dispatch.outcome {
            Outcome::Handler { function, definition, .. } => Some((*function, definition.clone())),
            _ => None,
        }
    }

    /// Pair independently replayed S08 operations for unchanged tagged bodies.
    /// Cross-version mappings, transformations and untagged positions require
    /// separate evidence. A codec read alone is not proof of consumption.
    pub fn fields<'a>(&self, capture: &Capture, direction: Direction,
        written: &Trace<'a>, read: &Trace<'_>) -> Result<Vec<Transfer<'a>>> {
        let receipt = &capture.exchange;
        let (_, handler) = self.handler().ok_or(Error::Invalid)?;
        if receipt.path != self.path || receipt.handler != handler { return Err(Error::Invalid); }
        let pair = match direction {
            Direction::Request => {
                let body = self.request.body.as_ref().and_then(|v| v.resolved.as_ref()).ok_or(Error::Unsupported)?;
                if Id::from(Sha256::digest(body.as_bytes())) != written.frame.object {
                    return Err(Error::Digest);
                }
                receipt.request.as_ref()
            }
            Direction::Response => receipt.response.as_ref(),
        }.ok_or(Error::Invalid)?;
        if pair.encode != written.frame || pair.decode != read.frame
            || written.rejected.is_some() || read.rejected.is_some()
        { return Err(Error::Invalid); }
        if written.frame.version != read.frame.version || written.frame.definition != read.frame.definition {
            return Err(Error::Unsupported);
        }
        if written.steps.len() != read.steps.len() { return Err(Error::Invalid); }
        let mut out = vec![];
        for (w, r) in written.steps.iter().zip(&read.steps) {
            if w.field != r.field || w.event.bytes != r.event.bytes || w.event.value != r.event.value {
                return Err(Error::Invalid);
            }
            let Location::Tagged { scope, declaration: Some(declaration), number, .. } = w.field
                else { continue };
            let (Access::Write { origin }, Access::Read { consumer: Some(consumer) })
                = (w.event.access, r.event.access) else { continue };
            out.push(Transfer {
                evidence: capture.object, run: receipt.run, transaction: receipt.transaction,
                direction, scope, declaration, number, bytes: r.event.value.clone(),
                origin, writer: w.event.site, reader: r.event.site, consumer,
            });
        }
        Ok(out)
    }
}
