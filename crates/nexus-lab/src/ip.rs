//! Public addresses, and what registries and local databases know about them.

use std::{net::IpAddr, path::Path, time::Duration};

use maxminddb::{geoip2, Reader};
use nexus_core::{now, Error, Result};
use nexus_net::{
    egress,
    proxy::{is_internal, Upstream},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Public registration data service that forwards to the responsible registry.
const RDAP: &str = "https://rdap.org/ip/";
const LIMIT: Duration = Duration::from_secs(15);
const MAX_ANSWER: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub address: Option<IpAddr>,
    pub error: Option<String>,
}

/// The addresses that websites see on one way to the internet.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Egress {
    /// Name of the proxy, or `None` for the direct connection.
    pub proxy: Option<String>,
    /// Configured address of the proxy. Not necessarily where traffic leaves.
    pub endpoint: Option<String>,
    pub v4: Address,
    pub v6: Address,
    pub checked_at: String,
}

pub async fn inspect(upstream: Option<&Upstream>, v4_url: &str, v6_url: &str) -> Egress {
    let ask = |url: String, any: IpAddr| async move {
        let answer = match upstream {
            Some(upstream) => egress::proxy_ip(upstream, &url).await,
            // Binding to an address family makes sure that this family is used.
            None => egress::direct_ip(&url, Some(any)).await,
        };
        match answer {
            Ok(ip) if ip.is_ipv4() == any.is_ipv4() => Address { address: Some(ip), error: None },
            Ok(_) => Address { address: None, error: Some("the test service saw the other address family".into()) },
            Err(error) => Address { address: None, error: Some(error.message) },
        }
    };
    let (v4, v6) = tokio::join!(
        ask(v4_url.to_owned(), IpAddr::from([0, 0, 0, 0])),
        ask(v6_url.to_owned(), IpAddr::from([0_u16; 8]))
    );
    Egress {
        proxy: upstream.map(|u| u.name.clone()),
        endpoint: upstream.map(|u| format!("{}:{}", u.host, u.port)),
        v4,
        v6,
        checked_at: now(),
    }
}

/// One source's statement about an address.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    pub source: String,
    pub limitation: String,
    pub checked_at: String,
    pub error: Option<String>,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub asn: Option<u32>,
    pub organisation: Option<String>,
    pub network: Option<String>,
    pub allocation: Option<String>,
}

fn source(source: &str, limitation: &str) -> Metadata {
    Metadata { source: source.into(), limitation: limitation.into(), checked_at: now(), ..Default::default() }
}

/// Ask every configured source. The registry learns the address that is asked about.
pub async fn describe(address: IpAddr, city_db: &str, asn_db: &str) -> Result<Vec<Metadata>> {
    if is_internal(address) {
        return Err(Error::invalid("this address is not public, so no registry knows it"));
    }
    let mut sources = vec![registry(address).await];
    if !city_db.is_empty() {
        sources.push(city(Path::new(city_db), address));
    }
    if !asn_db.is_empty() {
        sources.push(network(Path::new(asn_db), address));
    }
    Ok(sources)
}

async fn registry(address: IpAddr) -> Metadata {
    let empty =
        source("RDAP", "Who the address is registered to. The country is that of the registration, not a location.");
    match ask_registry(address).await {
        Ok(answer) => read_registry(&answer, empty),
        Err(error) => Metadata { error: Some(error), ..empty },
    }
}

async fn ask_registry(address: IpAddr) -> std::result::Result<Value, String> {
    let failed = |error: reqwest::Error| format!("the registry could not be asked: {error}");
    let client = reqwest::Client::builder().no_proxy().timeout(LIMIT).build().map_err(failed)?;
    let request = client.get(format!("{RDAP}{address}")).header("accept", "application/rdap+json");
    let mut response = request.send().await.and_then(reqwest::Response::error_for_status).map_err(failed)?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_ANSWER {
            return Err("the registry sent too much data".into());
        }
    }
    serde_json::from_slice(&body).map_err(|_| "the registry sent an answer that cannot be read".into())
}

fn read_registry(answer: &Value, empty: Metadata) -> Metadata {
    let text = |field: &str| answer[field].as_str().filter(|t| !t.is_empty()).map(str::to_owned);
    // Contact cards are lists of [name, parameters, type, value].
    let organisation = answer["entities"].as_array().and_then(|entities| {
        let role = |wanted: &str| {
            entities.iter().find(|e| e["roles"].as_array().is_some_and(|roles| roles.iter().any(|r| r == wanted)))
        };
        let card = role("registrant").or_else(|| role("administrative"))?["vcardArray"][1].as_array()?;
        card.iter().find(|field| field[0] == "fn")?[3].as_str().map(str::to_owned)
    });
    let range = text("startAddress").zip(text("endAddress")).map(|(start, end)| format!("{start} - {end}"));
    Metadata {
        country: text("country").map(|country| country.to_uppercase()),
        organisation: organisation.or_else(|| text("name")),
        network: range,
        allocation: text("type"),
        ..empty
    }
}

fn open(path: &Path) -> std::result::Result<Reader<Vec<u8>>, String> {
    Reader::open_readfile(path).map_err(|_| "the database file could not be read".into())
}

fn city(path: &Path, address: IpAddr) -> Metadata {
    let empty = source("Local city database", "Location is an estimate and can be far off.");
    let read = || {
        let reader = open(path)?;
        let found = reader.lookup(address).and_then(|r| r.decode::<geoip2::City>()).map_err(|e| e.to_string())?;
        found.ok_or_else(|| "the database does not know this address".to_owned()).map(|city| Metadata {
            country: city.country.iso_code.map(str::to_owned),
            region: city.subdivisions.first().and_then(|s| s.names.english).map(str::to_owned),
            city: city.city.names.english.map(str::to_owned),
            ..empty.clone()
        })
    };
    read().unwrap_or_else(|error: String| Metadata { error: Some(error), ..empty.clone() })
}

fn network(path: &Path, address: IpAddr) -> Metadata {
    let empty = source("Local network database", "As recent as the file on this computer.");
    let read = || {
        let reader = open(path)?;
        let found = reader.lookup(address).and_then(|r| r.decode::<geoip2::Asn>()).map_err(|e| e.to_string())?;
        found.ok_or_else(|| "the database does not know this address".to_owned()).map(|asn| Metadata {
            asn: asn.autonomous_system_number,
            organisation: asn.autonomous_system_organization.map(str::to_owned),
            ..empty.clone()
        })
    };
    read().unwrap_or_else(|error: String| Metadata { error: Some(error), ..empty.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn registry_answers_are_read() {
        let answer = json!({
            "name": "EXAMPLE-NET", "country": "id", "type": "ALLOCATED PA",
            "startAddress": "198.51.100.0", "endAddress": "198.51.100.255",
            "entities": [
                { "roles": ["abuse"], "vcardArray": ["vcard", [["fn", {}, "text", "Abuse desk"]]] },
                { "roles": ["registrant"], "vcardArray": ["vcard", [["version", {}, "text", "4.0"], ["fn", {}, "text", "Example Ltd"]]] }
            ]
        });
        let data = read_registry(&answer, source("RDAP", ""));
        assert_eq!((data.country.as_deref(), data.organisation.as_deref()), (Some("ID"), Some("Example Ltd")));
        assert_eq!(data.network.as_deref(), Some("198.51.100.0 - 198.51.100.255"));
        let bare = read_registry(&json!({ "name": "ONLY-NAME" }), source("RDAP", ""));
        assert_eq!((bare.organisation.as_deref(), bare.country), (Some("ONLY-NAME"), None));
    }

    #[test]
    fn a_missing_database_is_an_error_not_a_guess() {
        let data = city(Path::new("/does/not/exist.mmdb"), "1.1.1.1".parse().unwrap());
        assert!(data.error.is_some() && data.country.is_none());
    }

    #[tokio::test]
    async fn private_addresses_are_never_sent_out() {
        for address in ["192.168.1.1", "127.0.0.1", "fe80::1", "100.64.0.1"] {
            assert!(describe(address.parse().unwrap(), "", "").await.is_err(), "{address}");
        }
    }
}
