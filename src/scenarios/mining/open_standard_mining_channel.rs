//! `OpenStandardMiningChannel` and `.Success` (M-OSMC-*, M-OSMCS-*).

use stratum_apps::stratum_core::{
    mining_sv2::OpenStandardMiningChannelOwned,
    parsers_sv2::{AnyMessageOwned, CommonMessagesOwned, MiningOwned},
};

use super::super::ScenarioResult;
use crate::{
    client::{ReadOutcome, TestClient, DEFAULT_MSG_TIMEOUT},
    endpoint::Endpoint,
    scenarios::{ScenarioError, ScenarioFn},
};

const REQUEST_ID: u32 = 1;

/// `REQUIRES_EXTENDED_CHANNELS`, bit 1 of `SetupConnection.Success.flags` on a
/// Mining Protocol connection (§5.3.1).
const REQUIRES_EXTENDED_CHANNELS: u32 = 1 << 1;

// ---------------------------------------------------------------------------
// M-OSMCS-1 — `request_id` echo on `OpenStandardMiningChannel.Success`
// ---------------------------------------------------------------------------

/// The endpoint MUST echo `request_id` in `OpenStandardMiningChannel.Success`.
///
/// Covers: M-OSMCS-1
pub async fn request_id_echo(endpoint: Endpoint) -> ScenarioResult {
    let client = TestClient::connect(&endpoint).await?;

    let open = OpenStandardMiningChannelOwned {
        request_id: REQUEST_ID,
        user_identity: endpoint.user_identity.clone().try_into().unwrap(),
        nominal_hash_rate: 1_000_000.0,
        max_target: [0xff_u8; 32].into(),
    };
    let m = client.open_standard_channel(open).await?;
    if m.request_id != REQUEST_ID {
        return Err(format!("request_id must echo {REQUEST_ID}, got {}", m.request_id).into());
    }
    Ok(Some(format!(
        "channel_id={}, group_channel_id={}",
        m.channel_id, m.group_channel_id
    )))
}

// ---------------------------------------------------------------------------
// M-OSMC-3 — no response to standard channel open
// ---------------------------------------------------------------------------

/// The endpoint MUST answer a satisfiable `OpenStandardMiningChannel` with
/// `OpenStandardMiningChannel.Success` or `OpenMiningChannel.Error` (§5.3.2).
///
/// Either answer passes: refusing the channel is the endpoint's choice, and
/// whether a refusal was justified is other scenarios' concern, as is whether
/// the answer echoes `request_id`. Messages that answer something else are
/// skipped. Silence until the message timeout fails, and so does a connection
/// the endpoint closes before answering, since a close is not one of the two
/// answers §5.3.2 allows.
///
/// The open is only sent on a connection the endpoint accepted with
/// `SetupConnection.Success`. When that `.Success` sets
/// `REQUIRES_EXTENDED_CHANNELS`, the client must not request a standard
/// channel (§5.3.1), so the scenario is not exercised. A transport failure, or
/// a close from the test client, is not exercised too: neither shows what the
/// endpoint sent.
///
/// Covers: M-OSMC-3
pub async fn open_is_answered(endpoint: Endpoint) -> ScenarioResult {
    let client = TestClient::connect(&endpoint).await?;

    let flags = match client
        .next_from_server_or_closed_within(DEFAULT_MSG_TIMEOUT)
        .await
    {
        ReadOutcome::Message(_, AnyMessageOwned::Common(CommonMessagesOwned::SetupConnectionSuccess(m))) => m.flags,
        ReadOutcome::Message(_, AnyMessageOwned::Common(CommonMessagesOwned::SetupConnectionError(e))) => {
            let code = e.error_code.as_str();
            return Err(ScenarioError::not_exercised(format!(
                "the endpoint refused SetupConnection (error_code=\"{code}\"), so no channel could be requested"
            )));
        }
        ReadOutcome::Message(msg_type, _) => {
            return Err(ScenarioError::not_exercised(format!(
                "expected a SetupConnection response, got 0x{msg_type:02x}, so no channel was requested"
            )))
        }
        other => {
            return Err(ScenarioError::not_exercised(format!(
                "no SetupConnection response ({}), so no channel was requested",
                describe(&other)
            )))
        }
    };
    if flags & REQUIRES_EXTENDED_CHANNELS != 0 {
        return Err(ScenarioError::not_exercised(
            "SetupConnection.Success sets REQUIRES_EXTENDED_CHANNELS, so the client must not request a standard channel (§5.3.1)",
        ));
    }

    let open = OpenStandardMiningChannelOwned {
        request_id: REQUEST_ID,
        user_identity: endpoint.user_identity.clone().try_into().unwrap(),
        nominal_hash_rate: 1_000_000.0,
        max_target: [0xff_u8; 32].into(),
    };
    if let Err(e) = client
        .send(AnyMessageOwned::Mining(
            MiningOwned::OpenStandardMiningChannel(open),
        ))
        .await
    {
        return Err(ScenarioError::not_exercised(format!(
            "OpenStandardMiningChannel could not be sent: {e}"
        )));
    }

    let deadline = tokio::time::Instant::now() + DEFAULT_MSG_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match client.next_from_server_or_closed_within(remaining).await {
            ReadOutcome::Message(
                _,
                AnyMessageOwned::Mining(MiningOwned::OpenStandardMiningChannelSuccess(m)),
            ) => {
                return Ok(Some(format!(
                    "OpenStandardMiningChannel.Success (channel_id={})",
                    m.channel_id
                )))
            }
            ReadOutcome::Message(_, AnyMessageOwned::Mining(MiningOwned::OpenMiningChannelError(e))) => {
                let code = e.error_code.as_str();
                return Ok(Some(format!(
                    "OpenMiningChannel.Error (error_code=\"{code}\")"
                )));
            }
            ReadOutcome::Message(..) => continue,
            ReadOutcome::Timeout => {
                return Err(format!(
                    "no OpenStandardMiningChannel.Success or OpenMiningChannel.Error within {DEFAULT_MSG_TIMEOUT:?}; §5.3.2 requires one of them"
                )
                .into())
            }
            ReadOutcome::PeerClosed => {
                return Err(
                    "the endpoint closed the connection without answering OpenStandardMiningChannel; §5.3.2 requires OpenStandardMiningChannel.Success or OpenMiningChannel.Error"
                        .into(),
                )
            }
            other @ (ReadOutcome::ClientClosed | ReadOutcome::TransportFailed(_)) => {
                return Err(ScenarioError::not_exercised(format!(
                    "{} while waiting for the answer to OpenStandardMiningChannel",
                    describe(&other)
                )))
            }
        }
    }
}

/// Describes a read that ended without a message.
fn describe(outcome: &ReadOutcome) -> String {
    match outcome {
        ReadOutcome::Message(msg_type, _) => format!("got 0x{msg_type:02x}"),
        ReadOutcome::Timeout => format!("nothing arrived within {DEFAULT_MSG_TIMEOUT:?}"),
        ReadOutcome::PeerClosed => "the endpoint closed the connection".to_string(),
        ReadOutcome::ClientClosed => "the test client closed the connection".to_string(),
        ReadOutcome::TransportFailed(error) => format!("the connection failed: {error}"),
    }
}

// ---------------------------------------------------------------------------
// registry entries for this module
// ---------------------------------------------------------------------------

pub fn entries() -> Vec<(&'static str, ScenarioFn)> {
    vec![
        ("M-OSMC-3 open-is-answered", |e| {
            Box::pin(open_is_answered(e))
        }),
        ("M-OSMCS-1 request-id-echo", |e| {
            Box::pin(request_id_echo(e))
        }),
    ]
}
