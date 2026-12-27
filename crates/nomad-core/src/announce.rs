// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) rsNomad contributors

//! Build and send `nomadnetwork.node` announces with UTF-8 display-name app data.
//!
//! Production announces go through rsReticulum's destination stamper so they
//! carry the Reticulum 1.6 stamp/link-cost extension. Reticulum 1.6.2 peers
//! filter unstamped announces (`Transport.STAMPS_ENFORCED`).

use bytes::Bytes;
use rns_identity::destination::{DestType, Destination, DestinationError, Direction};
use rns_identity::identity::Identity;
use rns_runtime::destination_stamper;
use rns_transport::messages::{OutboundRequest, TransportMessage};
use tokio::sync::mpsc;

use crate::error::NomadError;
use crate::paths::NOMAD_NODE_ASPECT;

/// Max UTF-8 bytes included as announce / display-name app data.
pub const MAX_ANNOUNCE_NAME_BYTES: usize = 256;

/// Destination hash for `nomadnetwork.node` under `identity`.
pub fn nomad_destination_hash(identity: &Identity) -> [u8; 16] {
    Destination::hash_from_name_and_identity(NOMAD_NODE_ASPECT, Some(&identity.hash))
}

/// Trim, strip control characters, and UTF-8-safe truncate to [`MAX_ANNOUNCE_NAME_BYTES`].
pub fn clamp_node_name(name: &str) -> String {
    let mut name: String = name.trim().chars().filter(|c| !c.is_control()).collect();
    if name.len() > MAX_ANNOUNCE_NAME_BYTES {
        let mut end = MAX_ANNOUNCE_NAME_BYTES;
        while end > 0 && !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
    }
    name
}

/// Build an unstamped announce packet with optional UTF-8 display name as app data.
///
/// Wire-shape helper for tests and callers that must inspect the pre-1.6
/// encoding. Production announces use [`build_stamped_nomad_announce_packet`],
/// which appends the destination stamp extension.
pub fn build_nomad_announce_packet(
    identity: &Identity,
    display_name: Option<&str>,
) -> Result<Vec<u8>, NomadError> {
    let app_data_owned = display_name.map(clamp_node_name).filter(|s| !s.is_empty());
    let app_data = app_data_owned.as_ref().map(|s| s.as_bytes());
    let announce =
        rns_identity::announce::AnnounceData::create(identity, NOMAD_NODE_ASPECT, app_data, None)
            .map_err(|e| NomadError::message(e.to_string()))?;
    let dest_hash = nomad_destination_hash(identity);
    let flags = rns_wire::flags::PacketFlags {
        header_type: rns_wire::flags::HeaderType::Header1,
        context_flag: false,
        transport_type: rns_wire::flags::TransportType::Broadcast,
        destination_type: rns_wire::flags::DestinationType::Single,
        packet_type: rns_wire::flags::PacketType::Announce,
    };
    let header = rns_wire::header::PacketHeader {
        flags,
        hops: 0,
        transport_id: None,
        destination_hash: dest_hash,
        context: rns_wire::context::PacketContext::None,
    };
    let mut raw = header.pack();
    raw.extend_from_slice(&announce.pack());
    Ok(raw)
}

/// Build a stamped announce packet with optional UTF-8 display name as app data.
///
/// Stamping waits for the destination proof-of-work the runtime policy asks
/// for; the runtime persists it, so later announces reuse it. `Ok(None)` from
/// the stamper means emission was cancelled (shutdown or superseded).
pub async fn build_stamped_nomad_announce_packet(
    identity: &Identity,
    display_name: Option<&str>,
) -> Result<Vec<u8>, NomadError> {
    let app_data_owned = display_name.map(clamp_node_name).filter(|s| !s.is_empty());
    let app_data = app_data_owned.as_ref().map(|s| s.as_bytes());
    let dest_hash = nomad_destination_hash(identity);
    let mut destination = Destination::new(
        Some(identity),
        Direction::In,
        DestType::Single,
        NOMAD_NODE_ASPECT,
    )
    .map_err(|e| NomadError::message(format!("nomad announce destination: {e}")))?;
    if destination.hash != dest_hash {
        return Err(NomadError::message(format!(
            "nomad announce dest hash mismatch (expected {}, got {})",
            hex::encode(dest_hash),
            hex::encode(destination.hash)
        )));
    }
    match destination_stamper::announce_packet(
        &mut destination,
        identity,
        app_data,
        None,
        false,
        None,
    )
    .await
    {
        Ok(Some(raw)) => Ok(raw),
        Ok(None) => Err(NomadError::message(
            "nomad announce cancelled before its stamp was ready",
        )),
        Err(DestinationError::AnnounceTooLarge(size)) => Err(NomadError::message(format!(
            "nomad announce too large ({size} bytes)"
        ))),
        Err(e) => Err(NomadError::message(format!("nomad announce: {e}"))),
    }
}

/// Queue one stamped announce on the transport without blocking the caller.
///
/// Link-manager announce callbacks are synchronous, so stamp generation runs on
/// a spawned task and the packet is queued when ready.
pub fn send_nomad_announce_try(
    transport_tx: &mpsc::Sender<TransportMessage>,
    identity: &Identity,
    display_name: Option<&str>,
) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::warn!("nomad announce skipped: no async runtime");
        return;
    };
    let transport_tx = transport_tx.clone();
    let identity = identity.clone();
    let display_name = display_name.map(str::to_string);
    handle.spawn(async move {
        let raw =
            match build_stamped_nomad_announce_packet(&identity, display_name.as_deref()).await {
                Ok(raw) => raw,
                Err(e) => {
                    tracing::warn!(error = %e, "failed to build nomad announce");
                    return;
                }
            };
        let dest_hash = nomad_destination_hash(&identity);
        if transport_tx
            .try_send(TransportMessage::Outbound(OutboundRequest {
                raw: Bytes::from(raw),
                destination_hash: dest_hash,
            }))
            .is_err()
        {
            tracing::debug!("nomad announce dropped (transport channel full)");
        }
    });
}

/// Awaited stamped announce send.
pub async fn send_nomad_announce(
    transport_tx: &mpsc::Sender<TransportMessage>,
    identity: &Identity,
    display_name: Option<&str>,
) -> Result<(), NomadError> {
    let raw = build_stamped_nomad_announce_packet(identity, display_name).await?;
    let dest_hash = nomad_destination_hash(identity);
    transport_tx
        .send(TransportMessage::Outbound(OutboundRequest {
            raw: Bytes::from(raw),
            destination_hash: dest_hash,
        }))
        .await
        .map_err(|_| NomadError::TransportClosed)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use rns_identity::announce::{
        ANNOUNCE_EXT_LENGTH, ANNOUNCE_EXT_MARKER, AnnounceData, AnnounceStampExt,
    };
    use rns_identity::destination::AnnounceTime;
    use rns_runtime::destination_stamper;
    use rns_transport::stamps::StampPolicy;

    use super::*;

    async fn stamp_policy_lock() -> tokio::sync::MutexGuard<'static, ()> {
        static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
            .lock()
            .await
    }

    fn configure_unstamped() {
        destination_stamper::configure(
            StampPolicy {
                stamp_destinations: false,
                ..StampPolicy::default()
            },
            None,
        );
    }

    fn announce_app_data(raw: &[u8]) -> Vec<u8> {
        let (header, offset) =
            rns_wire::header::PacketHeader::unpack(raw).expect("announce header");
        let announce = AnnounceData::unpack(&raw[offset..], header.flags.context_flag)
            .expect("announce payload");
        announce.app_data.unwrap_or_default()
    }

    /// The destination hash differs from the identity hash.
    #[test]
    fn destination_hash_differs_from_identity_hash() {
        let identity = Identity::new();
        let dest = nomad_destination_hash(&identity);
        assert_ne!(dest, identity.hash);
    }

    /// An announce packet is built and is not empty.
    #[test]
    fn announce_packet_nonempty() {
        let identity = Identity::new();
        let raw = build_nomad_announce_packet(&identity, Some("Demo Node")).unwrap();
        assert!(raw.len() > 64);
    }

    /// The announced display name is capped in length.
    #[test]
    fn announce_name_is_length_capped() {
        let identity = Identity::new();
        let huge = "n".repeat(MAX_ANNOUNCE_NAME_BYTES + 100);
        let raw = build_nomad_announce_packet(&identity, Some(&huge)).unwrap();
        let short =
            build_nomad_announce_packet(&identity, Some(&"n".repeat(MAX_ANNOUNCE_NAME_BYTES)))
                .unwrap();
        assert_eq!(raw.len(), short.len());
    }

    /// No packet is built for a missing or empty name.
    #[test]
    fn announce_packet_none_and_empty_name() {
        let identity = Identity::new();
        let none = build_nomad_announce_packet(&identity, None).unwrap();
        let empty = build_nomad_announce_packet(&identity, Some("   ")).unwrap();
        assert_eq!(none.len(), empty.len());
        assert!(!none.is_empty());
    }

    /// Clamping a name trims it, strips control characters and cuts on a character boundary.
    #[test]
    fn clamp_trims_strips_controls_and_truncates_utf8() {
        assert_eq!(clamp_node_name("  hi\nthere  "), "hithere");
        let huge = format!("{}{}", "a".repeat(MAX_ANNOUNCE_NAME_BYTES - 1), "😀😀");
        let clamped = clamp_node_name(&huge);
        assert!(clamped.len() <= MAX_ANNOUNCE_NAME_BYTES);
        assert!(clamped.is_char_boundary(clamped.len()));
        assert!(clamped.starts_with('a'));
    }

    /// Sending an announce on a closed channel reports that the transport is closed.
    #[tokio::test]
    async fn send_nomad_announce_closed_channel() {
        let _policy = stamp_policy_lock().await;
        configure_unstamped();
        let identity = Identity::new();
        let (tx, rx) = mpsc::channel(1);
        drop(rx);
        let err = send_nomad_announce(&tx, &identity, Some("x"))
            .await
            .unwrap_err();
        assert!(matches!(err, NomadError::TransportClosed));
    }

    /// The production builder appends the Reticulum 1.6 stamp/link-cost extension.
    #[tokio::test]
    async fn stamped_announce_appends_the_stamp_extension() {
        let _policy = stamp_policy_lock().await;
        let identity = Identity::new();

        configure_unstamped();
        let raw = build_stamped_nomad_announce_packet(&identity, Some("Demo"))
            .await
            .expect("unstamped announce");
        assert_eq!(announce_app_data(&raw), b"Demo");

        destination_stamper::configure(
            StampPolicy {
                stamp_destinations: true,
                destination_cost: 1.0,
                destination_value: 1.0,
                ..StampPolicy::default()
            },
            None,
        );
        let raw = build_stamped_nomad_announce_packet(&identity, Some("Demo"))
            .await
            .expect("stamped announce");
        let app_data = announce_app_data(&raw);
        assert!(app_data.starts_with(b"Demo"));
        assert!(app_data.len() >= b"Demo".len() + ANNOUNCE_EXT_LENGTH);
        assert_eq!(
            app_data[app_data.len() - ANNOUNCE_EXT_LENGTH],
            ANNOUNCE_EXT_MARKER
        );
    }

    /// The explicit-extension contract the builder relies on.
    #[test]
    fn announce_stamp_extension_is_appended_after_app_data() {
        let identity = Identity::new();
        let mut destination = Destination::new(
            Some(&identity),
            Direction::In,
            DestType::Single,
            NOMAD_NODE_ASPECT,
        )
        .expect("destination");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let time = AnnounceTime::new(now as u64, now).expect("announce time");
        let ext = AnnounceStampExt {
            stamp: [0x7A; 14],
            lr_cost: 12.5,
        };
        let raw = destination
            .announce_packet_with_ext_at(
                &identity,
                Some(b"Demo"),
                None,
                false,
                None,
                time,
                Some(&ext),
            )
            .expect("packet");
        let app_data = announce_app_data(&raw);
        assert_eq!(app_data.len(), b"Demo".len() + ANNOUNCE_EXT_LENGTH);
        assert_eq!(app_data[b"Demo".len()], ANNOUNCE_EXT_MARKER);
        assert_eq!(app_data[b"Demo".len() + 2..b"Demo".len() + 16], [0x7A; 14]);
    }
}
