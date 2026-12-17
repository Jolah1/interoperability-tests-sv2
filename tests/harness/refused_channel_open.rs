//! Regression tests for https://github.com/stratum-mining/interoperability-tests-sv2/issues/30.
//!
//! Scenarios that need an open channel cannot exercise their assertions when
//! the endpoint answers with `OpenMiningChannel.Error`. M-OEMCS-3 is the
//! exception: an error is a valid answer to its `min_extranonce_size` probe.

use integration_tests_sv2::{
    mocks::{ConnectionId, MockServer},
    utils::get_available_address,
};
use interoperability_tests_sv2::{app_type::AppType, scenarios::ScenarioError};
use stratum_apps::stratum_core::{
    mining_sv2::{
        OpenMiningChannelErrorOwned, MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL,
        MESSAGE_TYPE_OPEN_STANDARD_MINING_CHANNEL,
    },
    parsers_sv2::{AnyMessageOwned, MiningOwned},
};

use crate::common::{endpoint, mining_scenario, mock_mining_server};

const ERROR_CODE: &str = "refused-by-harness";

#[derive(Clone, Copy)]
enum ChannelKind {
    Standard,
    Extended,
}

impl ChannelKind {
    fn refusal_message(self) -> &'static str {
        match self {
            Self::Standard => "server refused a standard channel",
            Self::Extended => "server refused an extended channel",
        }
    }

    fn open_message_type(self) -> u8 {
        match self {
            Self::Standard => MESSAGE_TYPE_OPEN_STANDARD_MINING_CHANNEL,
            Self::Extended => MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL,
        }
    }
}

#[tokio::test]
async fn m_osmcs_1_refusal_is_not_exercised() {
    assert_refusal_not_exercised("M-OSMCS-1", ChannelKind::Standard).await;
}

#[tokio::test]
async fn m_nmj_1_refusal_is_not_exercised() {
    assert_refusal_not_exercised("M-NMJ-1", ChannelKind::Standard).await;
}

#[tokio::test]
async fn m_nmj_2_refusal_is_not_exercised() {
    assert_refusal_not_exercised("M-NMJ-2", ChannelKind::Standard).await;
}

#[tokio::test]
async fn m_oemcs_1_refusal_is_not_exercised() {
    assert_refusal_not_exercised("M-OEMCS-1", ChannelKind::Extended).await;
}

#[tokio::test]
async fn m_nemj_1_refusal_is_not_exercised() {
    assert_refusal_not_exercised("M-NEMJ-1", ChannelKind::Extended).await;
}

#[tokio::test]
async fn m_nemj_2_refusal_is_not_exercised() {
    assert_refusal_not_exercised("M-NEMJ-2", ChannelKind::Extended).await;
}

#[tokio::test]
async fn m_oemcs_3_refusal_is_a_valid_response() {
    let address = get_available_address();
    let pool = mock_mining_server(address).await;
    let scenario = mining_scenario("M-OEMCS-3");

    let result = tokio::select! {
        () = refuse_every_open(&pool, ChannelKind::Extended) => {
            panic!("the mock pool stopped before M-OEMCS-3 finished")
        }
        result = scenario(endpoint(address, AppType::MiningServer)) => result,
    };

    let detail = result
        .expect("an error is a valid answer to every min_extranonce_size probe")
        .expect("pass detail");
    for min in [4, 10, 32, 33] {
        assert!(detail.contains(&format!("min={min}")), "{detail}");
    }
    assert_eq!(detail.matches(ERROR_CODE).count(), 4, "{detail}");
}

async fn assert_refusal_not_exercised(scenario_id: &str, kind: ChannelKind) {
    let address = get_available_address();
    let pool = mock_mining_server(address).await;
    let scenario = mining_scenario(scenario_id);

    let result = tokio::select! {
        () = refuse_every_open(&pool, kind) => {
            panic!("the mock pool stopped before {scenario_id} finished")
        }
        result = scenario(endpoint(address, AppType::MiningServer)) => result,
    };

    match result {
        Err(ScenarioError::NotExercised(reason)) => {
            assert!(
                reason.contains(kind.refusal_message()),
                "{scenario_id}: {reason}"
            );
            assert!(
                reason.contains(&format!("error_code=\"{ERROR_CODE}\"")),
                "{scenario_id}: {reason}"
            );
        }
        other => panic!("{scenario_id}: expected a not-exercised result, got {other:?}"),
    }
}

async fn refuse_every_open(pool: &MockServer, kind: ChannelKind) {
    let mut connection = 0;
    loop {
        refuse_open(pool, connection, kind).await;
        connection += 1;
    }
}

async fn refuse_open(pool: &MockServer, connection: ConnectionId, kind: ChannelKind) {
    pool.wait_for_message_type(connection, kind.open_message_type())
        .await;
    let request_id = std::iter::from_fn(|| pool.next_message(connection))
        .find_map(|(_, message)| match (kind, message) {
            (
                ChannelKind::Standard,
                AnyMessageOwned::Mining(MiningOwned::OpenStandardMiningChannel(open)),
            ) => Some(open.request_id),
            (
                ChannelKind::Extended,
                AnyMessageOwned::Mining(MiningOwned::OpenExtendedMiningChannel(open)),
            ) => Some(open.request_id),
            _ => None,
        })
        .expect("the channel open is queued");

    pool.send(
        connection,
        AnyMessageOwned::Mining(MiningOwned::OpenMiningChannelError(
            OpenMiningChannelErrorOwned {
                request_id,
                error_code: ERROR_CODE
                    .try_into()
                    .expect("the error code is valid STR0_255"),
            },
        )),
    )
    .await;
}
