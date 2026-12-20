//! Probing whether an endpoint serves a defined Sv2 sub-protocol.
//!
//! C-SC-7 cannot assume that the protocol selected by the suite is the only
//! one an endpoint serves: nothing in the spec forbids one address from
//! serving more than one Sv2 sub-protocol. A `SetupConnection.Success` on its
//! own is not evidence that the endpoint serves the accepted protocol. The
//! probe sends the protocol's first client message and classifies what comes
//! back.

use integration_tests_sv2::mocks::CloseReason;
use stratum_apps::stratum_core::{
    binary_sv2::Str0255Owned,
    job_declaration_sv2::AllocateMiningJobTokenOwned,
    mining_sv2::OpenExtendedMiningChannelOwned,
    parsers_sv2::{AnyMessageOwned, JobDeclarationOwned, MiningOwned, TemplateDistributionOwned},
    template_distribution_sv2::CoinbaseOutputConstraintsOwned,
};

use crate::{
    app_type::AppType,
    client::{ReadOutcome, TestClient},
    scenarios::ScenarioError,
};

/// The `request_id` used by both the Mining and Job Declaration probes.
const PROBE_REQUEST_ID: u32 = 1;

/// The `min_extranonce_size` the Mining probe requests. It only needs a
/// terminal Mining message, so a low baseline maximises the chance of a
/// `.Success` without weakening the protocol-family check.
const PROBE_MIN_EXTRANONCE_SIZE: u16 = 4;

/// What an endpoint did after accepting a probe's `SetupConnection`.
#[derive(Debug)]
pub(crate) enum ProbeOutcome {
    /// The endpoint answered the opening request with a message from the
    /// accepted protocol's family.
    Serves { msg_type: u8 },
    /// The endpoint answered the opening request with a message from another
    /// protocol's family.
    WrongProtocol {
        got: AppType,
        msg_type: u8,
        msg: AnyMessageOwned,
    },
    /// The endpoint answered the opening request with a message from the
    /// expected protocol family, but not one of the messages that answers it.
    UnexpectedResponse { msg_type: u8, msg: AnyMessageOwned },
    /// The endpoint closed the connection before a reply could be read. The
    /// mock reports a peer close only once every frame received before it is
    /// queued, so no reply was received before the endpoint closed.
    ConnectionClosed,
    /// The connection ended for a reason that does not show what the endpoint
    /// sent: the test client closed it, or it failed in transport.
    ConnectionUncertain(String),
    /// No message from any protocol family arrived before the probe deadline.
    NoResponse,
}

/// Sends the first client message of `app_type` and classifies the first
/// protocol-family message that follows it.
///
/// The probe assumes the caller already consumed a `SetupConnection.Success`.
/// Common and extension messages are ignored while waiting, and every read
/// shares one deadline so a chatty endpoint cannot keep the probe alive. The
/// first protocol-family message must be one of the expected responses to the
/// request; another message from that family is not evidence that the endpoint
/// serves the protocol.
pub(crate) async fn probe_protocol(
    client: &TestClient,
    app_type: AppType,
    user_identity: &str,
) -> Result<ProbeOutcome, ScenarioError> {
    let probe = descriptor(app_type);
    let request = (probe.opening_request)(user_identity)?;
    if client.send(request).await.is_err() {
        return Ok(match client.close_reason().await {
            Some(CloseReason::Peer) => ProbeOutcome::ConnectionClosed,
            Some(CloseReason::Local) => ProbeOutcome::ConnectionUncertain(
                "the test client closed the connection".to_string(),
            ),
            Some(CloseReason::Transport(error)) => ProbeOutcome::ConnectionUncertain(error),
            None => ProbeOutcome::ConnectionUncertain("the connection is closed".to_string()),
        });
    }

    let deadline = tokio::time::Instant::now() + crate::client::DEFAULT_MSG_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Ok(ProbeOutcome::NoResponse);
        }
        match client.next_from_server_or_closed_within(remaining).await {
            ReadOutcome::Message(msg_type, msg) => match app_type_of(&msg) {
                Some(observed) if observed == app_type => {
                    return Ok(if (probe.is_expected_response)(&msg) {
                        ProbeOutcome::Serves { msg_type }
                    } else {
                        ProbeOutcome::UnexpectedResponse { msg_type, msg }
                    });
                }
                Some(got) => {
                    return Ok(ProbeOutcome::WrongProtocol { got, msg_type, msg });
                }
                None => continue,
            },
            ReadOutcome::Timeout => return Ok(ProbeOutcome::NoResponse),
            ReadOutcome::PeerClosed => return Ok(ProbeOutcome::ConnectionClosed),
            ReadOutcome::ClientClosed => {
                return Ok(ProbeOutcome::ConnectionUncertain(
                    "the test client closed the connection".to_string(),
                ))
            }
            ReadOutcome::TransportFailed(error) => {
                return Ok(ProbeOutcome::ConnectionUncertain(error))
            }
        }
    }
}

/// What the probe sends and accepts for one sub-protocol.
pub(crate) struct ProbeDescriptor {
    /// The name of the opening request.
    pub(crate) opening_request_name: &'static str,
    /// The messages that answer the opening request.
    pub(crate) expected_response_name: &'static str,
    /// The spec requirement that the server answer the opening request, or
    /// `None` when the spec does not mandate a reply.
    pub(crate) first_response_requirement: Option<&'static str>,
    /// Builds the opening request.
    opening_request: fn(&str) -> Result<AnyMessageOwned, ScenarioError>,
    /// Whether `msg` answers the opening request.
    is_expected_response: fn(&AnyMessageOwned) -> bool,
}

/// The probe configuration for `app_type`.
pub(crate) fn descriptor(app_type: AppType) -> ProbeDescriptor {
    match app_type {
        AppType::MiningServer => ProbeDescriptor {
            opening_request_name: "OpenExtendedMiningChannel",
            expected_response_name:
                "OpenExtendedMiningChannel.Success or OpenMiningChannel.Error",
            first_response_requirement: Some(
                "§5.3.4: the server MUST satisfy min_extranonce_size or respond with OpenMiningChannel.Error",
            ),
            opening_request: |user_identity| {
                Ok(AnyMessageOwned::Mining(MiningOwned::OpenExtendedMiningChannel(
                    OpenExtendedMiningChannelOwned {
                        request_id: PROBE_REQUEST_ID,
                        user_identity: str0255(user_identity)?,
                        nominal_hash_rate: 1_000_000.0,
                        max_target: [0xff_u8; 32].into(),
                        min_extranonce_size: PROBE_MIN_EXTRANONCE_SIZE,
                    },
                )))
            },
            is_expected_response: |msg| {
                matches!(
                    msg,
                    AnyMessageOwned::Mining(
                        MiningOwned::OpenExtendedMiningChannelSuccess(_)
                            | MiningOwned::OpenMiningChannelError(_)
                    )
                )
            },
        },
        AppType::JobDeclarationServer => ProbeDescriptor {
            opening_request_name: "AllocateMiningJobToken",
            expected_response_name: "AllocateMiningJobToken.Success",
            first_response_requirement: None,
            opening_request: |user_identity| {
                Ok(AnyMessageOwned::JobDeclaration(
                    JobDeclarationOwned::AllocateMiningJobToken(AllocateMiningJobTokenOwned {
                        user_identifier: str0255(user_identity)?,
                        request_id: PROBE_REQUEST_ID,
                    }),
                ))
            },
            is_expected_response: |msg| {
                matches!(
                    msg,
                    AnyMessageOwned::JobDeclaration(
                        JobDeclarationOwned::AllocateMiningJobTokenSuccess(_)
                    )
                )
            },
        },
        AppType::TemplateProvider => ProbeDescriptor {
            opening_request_name: "CoinbaseOutputConstraints",
            expected_response_name: "NewTemplate",
            first_response_requirement: Some(
                "§7: the server MUST immediately reply with the current best block template it has available to the client",
            ),
            opening_request: |_| {
                Ok(AnyMessageOwned::TemplateDistribution(
                    TemplateDistributionOwned::CoinbaseOutputConstraints(
                        CoinbaseOutputConstraintsOwned {
                            coinbase_output_max_additional_size: 0,
                            coinbase_output_max_additional_sigops: 0,
                        },
                    ),
                ))
            },
            is_expected_response: |msg| {
                matches!(
                    msg,
                    AnyMessageOwned::TemplateDistribution(
                        TemplateDistributionOwned::NewTemplate(_)
                    )
                )
            },
        },
    }
}

/// The app type whose protocol family `msg` belongs to, if it belongs to one.
fn app_type_of(msg: &AnyMessageOwned) -> Option<AppType> {
    match msg {
        AnyMessageOwned::Mining(_) => Some(AppType::MiningServer),
        AnyMessageOwned::JobDeclaration(_) => Some(AppType::JobDeclarationServer),
        AnyMessageOwned::TemplateDistribution(_) => Some(AppType::TemplateProvider),
        AnyMessageOwned::Common(_) | AnyMessageOwned::Extensions(_) => None,
    }
}

fn str0255(value: &str) -> Result<Str0255Owned, ScenarioError> {
    value.to_string().try_into().map_err(|_| {
        ScenarioError::Failed(format!(
            "user_identity ({} bytes) does not fit in a STR0_255 field",
            value.len()
        ))
    })
}
