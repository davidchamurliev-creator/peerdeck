use std::net::Ipv4Addr;

use ed25519_dalek::SigningKey;
use mainline::{Dht, MutableItem};
use opendepot_spec::DhtCatalogPointer;

use crate::error::P2pError;

const MAX_BEP44_PAYLOAD_BYTES: usize = 1000;

#[derive(Clone)]
pub struct DhtBep44Client {
    dht: Dht,
}

fn is_loopback_only_bootstrap(bootstrap: &[String]) -> bool {
    !bootstrap.is_empty()
        && bootstrap
            .iter()
            .all(|addr| addr.starts_with("127.0.0.1:") || addr.starts_with("localhost:"))
}

fn decode_public_key_hex(public_key_hex: &str) -> Result<[u8; 32], P2pError> {
    let raw = hex::decode(public_key_hex.trim())?;
    let len = raw.len();
    raw.try_into()
        .map_err(|_| P2pError::InvalidPublicKeyLength(len))
}

impl DhtBep44Client {
    pub fn new_public() -> Result<Self, P2pError> {
        let dht = Dht::client().map_err(|e| P2pError::Dht(e.to_string()))?;
        Ok(Self { dht })
    }

    pub fn new_with_bootstrap(bootstrap: Vec<String>) -> Result<Self, P2pError> {
        let normalized: Vec<String> = bootstrap
            .into_iter()
            .map(|addr| {
                if let Some(port) = addr.strip_prefix("0.0.0.0:") {
                    format!("127.0.0.1:{port}")
                } else {
                    addr
                }
            })
            .collect();
        let mut builder = Dht::builder();
        builder.bootstrap(&normalized);
        if is_loopback_only_bootstrap(&normalized) {
            builder.bind_address(Ipv4Addr::LOCALHOST);
        }
        let dht = builder.build().map_err(|e| P2pError::Dht(e.to_string()))?;
        Ok(Self { dht })
    }

    pub fn publish_catalog_pointer(
        &self,
        signing_key: &SigningKey,
        salt: &str,
        pointer: &DhtCatalogPointer,
    ) -> Result<(), P2pError> {
        let payload = serde_json::to_vec(pointer)?;
        if payload.len() > MAX_BEP44_PAYLOAD_BYTES {
            return Err(P2pError::DhtPayloadTooLarge {
                size: payload.len(),
                max: MAX_BEP44_PAYLOAD_BYTES,
            });
        }
        let seq = i64::try_from(pointer.seq)
            .map_err(|_| P2pError::DhtSequenceOutOfRange(pointer.seq))?;
        let salt_bytes = if salt.is_empty() {
            None
        } else {
            Some(salt.as_bytes())
        };
        let mainline_signer = mainline::SigningKey::from_bytes(&signing_key.to_bytes());
        let item = MutableItem::new(mainline_signer, &payload, seq, salt_bytes);
        self.dht
            .put_mutable(item, None)
            .map_err(|e| P2pError::Dht(e.to_string()))?;
        Ok(())
    }

    pub fn fetch_catalog_pointer(
        &self,
        public_key_hex: &str,
        salt: &str,
    ) -> Result<Option<DhtCatalogPointer>, P2pError> {
        let key_bytes = decode_public_key_hex(public_key_hex)?;
        let salt_bytes = if salt.is_empty() {
            None
        } else {
            Some(salt.as_bytes())
        };
        let maybe_item = self.dht.get_mutable_most_recent(&key_bytes, salt_bytes);
        match maybe_item {
            Some(item) => {
                let pointer: DhtCatalogPointer = serde_json::from_slice(item.value())?;
                Ok(Some(pointer))
            }
            None => Ok(None),
        }
    }
}
