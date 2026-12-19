use crate::db::StateStore;
use crate::identity::format_device_id;
use crate::types::{
    ArgoEvent, ConflictPolicy, DeviceOs, IncomingPolicy, PeerView, DISCOVERY_PORT,
    MDNS_SERVICE_TYPE, MULTICAST_ADDR,
};
#[cfg(not(target_os = "android"))]
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

const OFFLINE_TIMEOUT: Duration = Duration::from_secs(15);
const ANNOUNCE_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UdpAnnouncement {
    v: u8,
    id: String,
    name: String,
    os: DeviceOs,
    port: u16,
    fp: String,
    #[serde(default)]
    reply: bool,
}

#[derive(Debug, Clone)]
pub struct DiscoveredPeer {
    pub device_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub ip: String,
    pub port: u16,
    pub cert_fp: String,
    pub last_seen_instant: Instant,
    pub last_seen_unix: i64,
    pub online: bool,
}

#[derive(Clone)]
pub struct PeerRegistry {
    self_id: String,
    discovered: Arc<RwLock<HashMap<String, DiscoveredPeer>>>,
    db: StateStore,
    events: broadcast::Sender<ArgoEvent>,
}

impl PeerRegistry {
    pub fn new(
        self_id: String,
        db: StateStore,
        events: broadcast::Sender<ArgoEvent>,
    ) -> Self {
        Self {
            self_id,
            discovered: Arc::new(RwLock::new(HashMap::new())),
            db,
            events,
        }
    }

    pub fn upsert_discovered(
        &self,
        device_id: String,
        name: String,
        os: DeviceOs,
        ip: String,
        port: u16,
        cert_fp: String,
    ) {
        if device_id == self.self_id || device_id.is_empty() {
            return;
        }
        let now_inst = Instant::now();
        let now_unix = chrono::Utc::now().timestamp();

        {
            let mut map = self.discovered.write().unwrap();
            map.insert(
                device_id.clone(),
                DiscoveredPeer {
                    device_id: device_id.clone(),
                    name: name.clone(),
                    os,
                    ip: ip.clone(),
                    port,
                    cert_fp: cert_fp.clone(),
                    last_seen_instant: now_inst,
                    last_seen_unix: now_unix,
                    online: true,
                },
            );
        }

        let _ = self.db.update_peer_endpoint(&device_id, &name, &ip, port);

        if let Some(view) = self.get_peer_view(&device_id) {
            let _ = self.events.send(ArgoEvent::PeerUpdated { peer: view });
        }
    }

    pub fn get_peer_view(&self, device_id: &str) -> Option<PeerView> {
        let disc = self.discovered.read().unwrap().get(device_id).cloned();
        let stored = self.db.get_peer(device_id).ok().flatten();

        match (disc, stored) {
            (Some(d), Some(s)) => Some(PeerView {
                device_id: s.device_id.clone(),
                display_id: format_device_id(&s.device_id),
                name: d.name,
                os: d.os,
                online: d.online,
                paired: true,
                ip: Some(d.ip),
                port: Some(d.port),
                cert_fp: Some(s.cert_fp),
                incoming_policy: s.incoming_policy,
                destination_dir: s.destination_dir,
                conflict_policy: s.conflict_policy,
                clipboard_sync: s.clipboard_sync,
                last_seen_at: Some(d.last_seen_unix),
            }),
            (Some(d), None) => Some(PeerView {
                device_id: d.device_id.clone(),
                display_id: format_device_id(&d.device_id),
                name: d.name,
                os: d.os,
                online: d.online,
                paired: false,
                ip: Some(d.ip),
                port: Some(d.port),
                cert_fp: Some(d.cert_fp),
                incoming_policy: IncomingPolicy::Ask,
                destination_dir: None,
                conflict_policy: ConflictPolicy::AutoRename,
                clipboard_sync: true,
                last_seen_at: Some(d.last_seen_unix),
            }),
            (None, Some(s)) => Some(PeerView {
                device_id: s.device_id.clone(),
                display_id: format_device_id(&s.device_id),
                name: s.name,
                os: s.os,
                online: false,
                paired: true,
                ip: s.last_ip,
                port: s.last_port,
                cert_fp: Some(s.cert_fp),
                incoming_policy: s.incoming_policy,
                destination_dir: s.destination_dir,
                conflict_policy: s.conflict_policy,
                clipboard_sync: s.clipboard_sync,
                last_seen_at: s.last_seen_at,
            }),
            (None, None) => None,
        }
    }

    pub fn list_peers(&self) -> Vec<PeerView> {
        let mut ids: Vec<String> = Vec::new();
        {
            let map = self.discovered.read().unwrap();
            for k in map.keys() {
                ids.push(k.clone());
            }
        }
        if let Ok(stored) = self.db.list_paired_peers() {
            for s in stored {
                if !ids.contains(&s.device_id) {
                    ids.push(s.device_id);
                }
            }
        }
        let mut views: Vec<PeerView> = ids
            .into_iter()
            .filter_map(|id| self.get_peer_view(&id))
            .collect();
        views.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then_with(|| b.paired.cmp(&a.paired))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        views
    }

    pub fn sweep_offline(&self) {
        let mut became_offline = Vec::new();
        {
            let mut map = self.discovered.write().unwrap();
            let now = Instant::now();
            for (id, peer) in map.iter_mut() {
                if peer.online && now.duration_since(peer.last_seen_instant) > OFFLINE_TIMEOUT {
                    peer.online = false;
                    became_offline.push(id.clone());
                }
            }
        }
        for id in became_offline {
            let _ = self.events.send(ArgoEvent::PeerOffline { device_id: id });
        }
    }
}

pub fn spawn_discovery_tasks(
    registry: PeerRegistry,
    device_id: String,
    cert_fp: String,
    listen_port: u16,
    db: StateStore,
    cancel: CancellationToken,
) {
    // 1. Offline sweeper
    {
        let reg = registry.clone();
        let tok = cancel.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(3));
            loop {
                tokio::select! {
                    _ = tok.cancelled() => break,
                    _ = ticker.tick() => reg.sweep_offline(),
                }
            }
        });
    }

    // 2. UDP Multicast discovery
    {
        let reg = registry.clone();
        let id = device_id.clone();
        let fp = cert_fp.clone();
        let db_c = db.clone();
        let tok = cancel.clone();
        tokio::spawn(async move {
            if let Err(e) = run_udp_discovery(reg, id, fp, listen_port, db_c, tok).await {
                tracing::warn!("UDP multicast discovery stopped: {e}");
            }
        });
    }

    // 3. mDNS/DNS-SD discovery (desktop; Android uses NsdManager via FFI)
    #[cfg(not(target_os = "android"))]
    {
        let reg = registry;
        let id = device_id;
        let fp = cert_fp;
        let tok = cancel;
        tokio::spawn(async move {
            if let Err(e) = run_mdns_discovery(reg, id, fp, listen_port, db, tok).await {
                tracing::warn!("mDNS discovery unavailable: {e}");
            }
        });
    }
    #[cfg(target_os = "android")]
    {
        let _ = (registry, device_id, cert_fp, listen_port, db, cancel);
    }
}

async fn run_udp_discovery(
    registry: PeerRegistry,
    device_id: String,
    cert_fp: String,
    listen_port: u16,
    db: StateStore,
    cancel: CancellationToken,
) -> std::io::Result<()> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    sock.set_reuse_address(true)?;
    #[cfg(unix)]
    sock.set_reuse_port(true)?;

    let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, DISCOVERY_PORT);
    sock.bind(&bind_addr.into())?;

    let mcast_ip: Ipv4Addr = MULTICAST_ADDR.parse().unwrap();
    let _ = sock.join_multicast_v4(&mcast_ip, &Ipv4Addr::UNSPECIFIED);

    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                if !v4.ip.is_loopback() {
                    let _ = sock.join_multicast_v4(&mcast_ip, &v4.ip);
                }
            }
        }
    }

    sock.set_multicast_loop_v4(false)?;
    sock.set_nonblocking(true)?;
    let std_sock: std::net::UdpSocket = sock.into();
    let udp = UdpSocket::from_std(std_sock)?;
    let mcast_target = SocketAddr::new(IpAddr::V4(mcast_ip), DISCOVERY_PORT);

    let mut ticker = tokio::time::interval(ANNOUNCE_INTERVAL);
    let mut buf = [0u8; 2048];

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = ticker.tick() => {
                let name = db.get_settings().map(|s| s.device_name).unwrap_or_else(|_| "Argo".into());
                let pkt = UdpAnnouncement {
                    v: 1,
                    id: device_id.clone(),
                    name,
                    os: DeviceOs::current(),
                    port: listen_port,
                    fp: cert_fp.clone(),
                    reply: false,
                };
                if let Ok(bytes) = serde_json::to_vec(&pkt) {
                    let _ = udp.send_to(&bytes, mcast_target).await;
                }
            }
            res = udp.recv_from(&mut buf) => {
                if let Ok((len, src)) = res {
                    if let Ok(ann) = serde_json::from_slice::<UdpAnnouncement>(&buf[..len]) {
                        if ann.v == 1 && ann.id != device_id && !ann.id.is_empty() {
                            registry.upsert_discovered(
                                ann.id,
                                ann.name,
                                ann.os,
                                src.ip().to_string(),
                                ann.port,
                                ann.fp,
                            );
                            if !ann.reply {
                                let name = db.get_settings().map(|s| s.device_name).unwrap_or_else(|_| "Argo".into());
                                let reply_pkt = UdpAnnouncement {
                                    v: 1,
                                    id: device_id.clone(),
                                    name,
                                    os: DeviceOs::current(),
                                    port: listen_port,
                                    fp: cert_fp.clone(),
                                    reply: true,
                                };
                                if let Ok(bytes) = serde_json::to_vec(&reply_pkt) {
                                    let target = SocketAddr::new(src.ip(), DISCOVERY_PORT);
                                    let _ = udp.send_to(&bytes, target).await;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
async fn run_mdns_discovery(
    registry: PeerRegistry,
    device_id: String,
    cert_fp: String,
    listen_port: u16,
    db: StateStore,
    cancel: CancellationToken,
) -> std::result::Result<(), String> {
    let mdns = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let name = db
        .get_settings()
        .map(|s| s.device_name)
        .unwrap_or_else(|_| "Argo".into());
    let host = format!("{}.local.", device_id.to_lowercase());

    let props = [
        ("v", "1"),
        ("id", device_id.as_str()),
        ("name", name.as_str()),
        ("os", DeviceOs::current().as_str()),
        ("fp", cert_fp.as_str()),
    ];

    let mut svc = ServiceInfo::new(
        MDNS_SERVICE_TYPE,
        &device_id,
        &host,
        "",
        listen_port,
        &props[..],
    )
    .map_err(|e| e.to_string())?;
    svc = svc.enable_addr_auto();

    if let Err(e) = mdns.register(svc) {
        tracing::warn!("mDNS register failed: {e}");
    }

    let receiver = mdns.browse(MDNS_SERVICE_TYPE).map_err(|e| e.to_string())?;

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = mdns.shutdown();
                break;
            }
            ev = receiver.recv_async() => {
                match ev {
                    Ok(ServiceEvent::ServiceResolved(info)) => {
                        let txt = info.get_properties();
                        let peer_id = txt.get_property_val_str("id").unwrap_or_default().to_string();
                        if peer_id.is_empty() || peer_id == device_id {
                            continue;
                        }
                        let peer_name = txt.get_property_val_str("name").unwrap_or("Argo Device").to_string();
                        let peer_os = DeviceOs::from_str_lossy(txt.get_property_val_str("os").unwrap_or("other"));
                        let peer_fp = txt.get_property_val_str("fp").unwrap_or_default().to_string();
                        let port = info.get_port();
                        if let Some(ip) = info.get_addresses_v4().into_iter().next() {
                            registry.upsert_discovered(
                                peer_id,
                                peer_name,
                                peer_os,
                                ip.to_string(),
                                port,
                                peer_fp,
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    }

    Ok(())
}
