//! Regression tests for https://github.com/stratum-mining/interoperability-tests-sv2/issues/64.
//!
//! M-OSMCS-1, M-NMJ-1 and M-NMJ-2 cannot assert anything until a standard
//! channel is opened. When no channel opens, they report not exercised; only a
//! channel that opened lets M-NMJ-1 fail on a missing first job, and M-NMJ-2
//! stays not exercised because no job arrived to inspect.

use integration_tests_sv2::{mocks::MockServer, utils::get_available_address};
use interoperability_tests_sv2::{app_type::AppType, scenarios::ScenarioError};
use stratum_apps::stratum_core::{
    mining_sv2::{
        OpenStandardMiningChannelSuccessOwned, MESSAGE_TYPE_OPEN_STANDARD_MINING_CHANNEL,
    },
    parsers_sv2::{AnyMessageOwned, MiningOwned},
};

use crate::common::{endpoint, mining_scenario, mock_mining_server};

#[tokio::test]
async fn unopened_standard_channel_is_not_exercised() {
    let address = get_available_address();
    let _pool = mock_mining_server(address).await;
    let endpoint = endpoint(address, AppType::MiningServer);

    let results = tokio::join!(
        mining_scenario("M-OSMCS-1")(endpoint.clone()),
        mining_scenario("M-NMJ-1")(endpoint.clone()),
        mining_scenario("M-NMJ-2")(endpoint.clone()),
    );

    for (id, result) in [
        ("M-OSMCS-1", results.0),
        ("M-NMJ-1", results.1),
        ("M-NMJ-2", results.2),
    ] {
        match result {
            Err(ScenarioError::NotExercised(reason)) => assert!(
                reason.contains("standard channel was not opened"),
                "{id}: {reason}"
            ),
            other => panic!("{id}: expected a not-exercised result, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn closed_standard_channel_is_not_exercised() {
    let address = get_available_address();
    let pool = mock_mining_server(address).await;
    let endpoint = endpoint(address, AppType::MiningServer);

    let results = tokio::select! {
        () = close_every_open(&pool) => {
            panic!("the mock pool stopped before the scenarios finished")
        }
        results = async {
            tokio::join!(
                mining_scenario("M-OSMCS-1")(endpoint.clone()),
                mining_scenario("M-NMJ-1")(endpoint.clone()),
                mining_scenario("M-NMJ-2")(endpoint.clone()),
            )
        } => results,
    };

    for (id, result) in [
        ("M-OSMCS-1", results.0),
        ("M-NMJ-1", results.1),
        ("M-NMJ-2", results.2),
    ] {
        match result {
            Err(ScenarioError::NotExercised(reason)) => assert!(
                reason.contains("standard channel was not opened"),
                "{id}: {reason}"
            ),
            other => panic!("{id}: expected a not-exercised result, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn opened_standard_channel_without_job_is_not_nmj_2_failure() {
    let address = get_available_address();
    let pool = mock_mining_server(address).await;
    let endpoint = endpoint(address, AppType::MiningServer);
    let nmj_1 = mining_scenario("M-NMJ-1");
    let nmj_2 = mining_scenario("M-NMJ-2");

    let (result_1, result_2) = tokio::select! {
        () = answer_open_and_stay_silent(&pool) => {
            panic!("the mock pool stopped before the scenarios finished")
        }
        results = async {
            tokio::join!(nmj_1(endpoint.clone()), nmj_2(endpoint.clone()))
        } => results,
    };

    match result_1 {
        Err(ScenarioError::Failed(reason)) => {
            assert!(
                reason.contains("timeout waiting for any message from endpoint"),
                "{reason}"
            );
        }
        other => panic!("M-NMJ-1: expected a failed result, got {other:?}"),
    }
    match result_2 {
        Err(ScenarioError::NotExercised(reason)) => {
            assert!(reason.contains("no first NewMiningJob arrived"), "{reason}");
        }
        other => panic!("M-NMJ-2: expected a not-exercised result, got {other:?}"),
    }
}

/// Closes every connection after receiving a standard channel open.
async fn close_every_open(pool: &MockServer) {
    let mut connection = 0;
    loop {
        pool.wait_for_message_type(connection, MESSAGE_TYPE_OPEN_STANDARD_MINING_CHANNEL)
            .await;
        pool.close(connection).await;
        connection += 1;
    }
}

/// Answers every standard channel open with `.Success`, then sends no job.
async fn answer_open_and_stay_silent(pool: &MockServer) {
    let mut connection = 0;
    loop {
        pool.wait_for_message_type(connection, MESSAGE_TYPE_OPEN_STANDARD_MINING_CHANNEL)
            .await;
        let request_id = std::iter::from_fn(|| pool.next_message(connection))
            .find_map(|(_, message)| match message {
                AnyMessageOwned::Mining(MiningOwned::OpenStandardMiningChannel(open)) => {
                    Some(open.request_id)
                }
                _ => None,
            })
            .expect("the channel open is queued");
        pool.send(
            connection,
            AnyMessageOwned::Mining(MiningOwned::OpenStandardMiningChannelSuccess(
                OpenStandardMiningChannelSuccessOwned {
                    request_id,
                    channel_id: connection as u32 + 1,
                    target: [0xff_u8; 32].into(),
                    extranonce_prefix: vec![0_u8; 4].try_into().unwrap(),
                    group_channel_id: 0,
                },
            )),
        )
        .await;
        connection += 1;
    }
}
