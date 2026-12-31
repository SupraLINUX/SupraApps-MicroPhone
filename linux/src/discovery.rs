//! Publicación del servicio mDNS/DNS-SD para que la app Android descubra este equipo.

use std::collections::HashMap;
use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceInfo};

use crate::protocol::SERVICE_TYPE;

pub struct Discovery {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Discovery {
    pub fn start(port: u16, hostname: &str, ips: &[String]) -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS: {e}"))?;
        let host_label = sanitize_label(hostname);
        let instance = format!("MicroPhone ({hostname})");
        let host = format!("{host_label}.local.");

        let mut props = HashMap::new();
        props.insert("version".to_string(), "1".to_string());
        props.insert("name".to_string(), hostname.to_string());

        // Publicamos solo las IPs de red reales (filtradas en main): si se usara
        // `enable_addr_auto` se anunciarían también las IPs de docker/veth y el
        // teléfono podría intentar conectarse a una de ellas.
        let ip_list = ips.join(",");
        let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host, ip_list.as_str(), port, props)
            .map_err(|e| format!("mDNS ServiceInfo: {e}"))?;
        let fullname = info.get_fullname().to_string();
        daemon
            .register(info)
            .map_err(|e| format!("mDNS register: {e}"))?;
        Ok(Self { daemon, fullname })
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        // Esperar a que el demonio mDNS procese el desregistro (envía el goodbye con TTL 0)
        // antes de apagarlo, para que el teléfono quite la tarjeta de inmediato.
        if let Ok(rx) = self.daemon.unregister(&self.fullname) {
            let _ = rx.recv_timeout(Duration::from_millis(700));
        }
        if let Ok(rx) = self.daemon.shutdown() {
            let _ = rx.recv_timeout(Duration::from_millis(700));
        }
    }
}

fn sanitize_label(hostname: &str) -> String {
    let mut s: String = hostname
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "microphone".into()
    } else {
        s.chars().take(63).collect()
    }
}
