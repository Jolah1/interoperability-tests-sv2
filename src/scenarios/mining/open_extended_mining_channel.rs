//! `OpenExtendedMiningChannel` and `.Success` (M-OEMC-*, M-OEMCS-*).

use stratum_apps::stratum_core::mining_sv2::OpenExtendedMiningChannelOwned;

use super::super::ScenarioResult;
use crate::{
    client::TestClient,
    endpoint::Endpoint,
    scenarios::{ScenarioError, ScenarioFn},
};

const REQUEST_ID: u32 = 1;

// ---------------------------------------------------------------------------
// M-OEMCS-1 — `request_id` echo on `OpenExtendedMiningChannel.Success`
// ---------------------------------------------------------------------------

/// A low `min_extranonce_size` for M-OEMCS-1, which only needs a `.Success`
/// envelope to check the `request_id` echo.
const REQUEST_ID_ECHO_MIN_EXTRANONCE_SIZE: u16 = 4;

/// The endpoint MUST echo `request_id` in `OpenExtendedMiningChannel.Success`.
///
/// Covers: M-OEMCS-1
pub async fn request_id_echo(endpoint: Endpoint) -> ScenarioResult {
    let client = TestClient::connect(&endpoint).await?;

    let open = OpenExtendedMiningChannelOwned {
        request_id: REQUEST_ID,
        user_identity: endpoint.user_identity.clone().try_into().unwrap(),
        nominal_hash_rate: 1_000_000.0,
        max_target: [0xff_u8; 32].into(),
        min_extranonce_size: REQUEST_ID_ECHO_MIN_EXTRANONCE_SIZE,
    };
    let m = client.open_extended_channel(open).await?.map_err(|e| {
        ScenarioError::not_exercised(format!(
            "server refused an extended channel (error_code=\"{}\")",
            e.error_code.as_str()
        ))
    })?;
    if m.request_id != REQUEST_ID {
        return Err(format!("request_id must echo {REQUEST_ID}, got {}", m.request_id).into());
    }
    Ok(Some(format!(
        "channel_id={}, group_channel_id={}, extranonce_size={}",
        m.channel_id, m.group_channel_id, m.extranonce_size
    )))
}

// ---------------------------------------------------------------------------
// M-OEMCS-3 — `extranonce_size >= min_extranonce_size`
// ---------------------------------------------------------------------------

/// `min_extranonce_size` values probed by M-OEMCS-3: a common baseline (4),
/// a value above common silent caps such as 6 (10), the protocol maximum (32),
/// and one byte past it (33), which no server can satisfy within the 32-byte
/// cap. A server may satisfy each request or answer with
/// `OpenMiningChannel.Error`; silently granting fewer bytes is the violation.
const MIN_EXTRANONCE_SIZE_PROBES: [u16; 4] = [4, 10, 32, 33];

/// The endpoint MUST satisfy every requested `min_extranonce_size` or refuse
/// that channel with `OpenMiningChannel.Error` (§5.3.4, §5.3.5). A `.Success`
/// granting fewer bytes than requested is a violation; refusing is not.
///
/// Covers: M-OEMCS-3
pub async fn extranonce_size_at_least_min(endpoint: Endpoint) -> ScenarioResult {
    let mut outcomes = Vec::with_capacity(MIN_EXTRANONCE_SIZE_PROBES.len());

    for min_extranonce_size in MIN_EXTRANONCE_SIZE_PROBES {
        let client = TestClient::connect(&endpoint).await?;

        let open = OpenExtendedMiningChannelOwned {
            request_id: REQUEST_ID,
            user_identity: endpoint.user_identity.clone().try_into().unwrap(),
            nominal_hash_rate: 1_000_000.0,
            max_target: [0xff_u8; 32].into(),
            min_extranonce_size,
        };

        let answer = client
            .open_extended_channel(open)
            .await
            .map_err(|e| for_probe(min_extranonce_size, e))?;

        match answer {
            Ok(m) if m.extranonce_size < min_extranonce_size => {
                return Err(format!(
                    "min_extranonce_size={min_extranonce_size}: server granted extranonce_size={}, smaller than requested",
                    m.extranonce_size
                )
                .into());
            }
            Ok(m) => outcomes.push(format!(
                "min={min_extranonce_size} -> extranonce_size={}",
                m.extranonce_size
            )),
            Err(e) => outcomes.push(format!(
                "min={min_extranonce_size} -> error_code=\"{}\"",
                e.error_code.as_str()
            )),
        };
    }

    Ok(Some(outcomes.join("; ")))
}

// ---------------------------------------------------------------------------
// M-OEMCS-6 — `extranonce_size <= 32`
// ---------------------------------------------------------------------------

/// The largest `extranonce_size` a server may grant (§5.3.4, §5.3.5).
const MAX_EXTRANONCE_SIZE: u16 = 32;

/// `min_extranonce_size` values probed by M-OEMCS-6: the limit itself, one
/// byte past it, and the largest `U16`, for a server that wraps or truncates
/// the field instead of validating it.
const EXTRANONCE_SIZE_LIMIT_PROBES: [u16; 3] =
    [MAX_EXTRANONCE_SIZE, MAX_EXTRANONCE_SIZE + 1, u16::MAX];

/// The endpoint MUST NOT grant an `extranonce_size` above 32 bytes (§5.3.4,
/// §5.3.5). Each probe may be answered with a `.Success` within the limit or
/// refused. A `.Success` granting fewer bytes than requested is M-OEMCS-3's
/// failure mode, not this scenario's.
///
/// Covers: M-OEMCS-6
pub async fn extranonce_size_at_most_32(endpoint: Endpoint) -> ScenarioResult {
    let mut outcomes = Vec::with_capacity(EXTRANONCE_SIZE_LIMIT_PROBES.len());

    for min_extranonce_size in EXTRANONCE_SIZE_LIMIT_PROBES {
        let client = TestClient::connect(&endpoint).await?;

        let open = OpenExtendedMiningChannelOwned {
            request_id: REQUEST_ID,
            user_identity: endpoint.user_identity.clone().try_into().unwrap(),
            nominal_hash_rate: 1_000_000.0,
            max_target: [0xff_u8; 32].into(),
            min_extranonce_size,
        };

        let answer = client
            .open_extended_channel(open)
            .await
            .map_err(|e| for_probe(min_extranonce_size, e))?;

        match answer {
            Ok(m) if m.extranonce_size > MAX_EXTRANONCE_SIZE => {
                return Err(format!(
                    "min_extranonce_size={min_extranonce_size}: server granted extranonce_size={}, above the {MAX_EXTRANONCE_SIZE}-byte limit",
                    m.extranonce_size
                )
                .into());
            }
            Ok(m) => outcomes.push(format!(
                "min={min_extranonce_size} -> extranonce_size={}",
                m.extranonce_size
            )),
            Err(e) => outcomes.push(format!(
                "min={min_extranonce_size} -> error_code=\"{}\"",
                e.error_code.as_str()
            )),
        };
    }

    Ok(Some(outcomes.join("; ")))
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

/// Prefixes `e` with the probe it came from, keeping its outcome: a probe whose
/// channel never opened leaves the scenario not exercised.
fn for_probe(min_extranonce_size: u16, e: ScenarioError) -> ScenarioError {
    let probe = format!("min_extranonce_size={min_extranonce_size}");
    match e {
        ScenarioError::Failed(reason) => ScenarioError::Failed(format!("{probe}: {reason}")),
        ScenarioError::NotExercised(reason) => {
            ScenarioError::NotExercised(format!("{probe}: {reason}"))
        }
    }
}

// ---------------------------------------------------------------------------
// registry entries for this module
// ---------------------------------------------------------------------------

pub fn entries() -> Vec<(&'static str, ScenarioFn)> {
    vec![
        ("M-OEMCS-1 request-id-echo", |e| {
            Box::pin(request_id_echo(e))
        }),
        ("M-OEMCS-3 extranonce-size-at-least-min", |e| {
            Box::pin(extranonce_size_at_least_min(e))
        }),
        ("M-OEMCS-6 extranonce-size-at-most-32", |e| {
            Box::pin(extranonce_size_at_most_32(e))
        }),
    ]
}
