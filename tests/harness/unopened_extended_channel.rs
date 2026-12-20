//! Regression tests for https://github.com/stratum-mining/interoperability-tests-sv2/issues/67.
//!
//! M-OEMCS-1, M-OEMCS-3, M-OEMCS-6, M-NEMJ-1 and M-NEMJ-2 cannot assert
//! anything until an extended channel is opened. When no channel opens, they
//! report not exercised; only a channel that opened lets M-NEMJ-1 fail on a
//! missing first job, and M-NEMJ-2 stays not exercised because no job arrived
//! to inspect.

use integration_tests_sv2::{mocks::MockServer, utils::get_available_address};
use interoperability_tests_sv2::{app_type::AppType, scenarios::ScenarioError};
use stratum_apps::stratum_core::{
    mining_sv2::{
        OpenExtendedMiningChannelSuccessOwned, MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL,
    },
    parsers_sv2::{AnyMessageOwned, MiningOwned},
};

use crate::common::{endpoint, mining_scenario, mock_mining_server};

#[tokio::test]
async fn unopened_extended_channel_is_not_exercised() {
    let address = get_available_address();
    let _pool = mock_mining_server(address).await;
    let endpoint = endpoint(address, AppType::MiningServer);

    let results = tokio::join!(
        mining_scenario("M-OEMCS-1")(endpoint.clone()),
        mining_scenario("M-OEMCS-3")(endpoint.clone()),
        mining_scenario("M-OEMCS-6")(endpoint.clone()),
        mining_scenario("M-NEMJ-1")(endpoint.clone()),
        mining_scenario("M-NEMJ-2")(endpoint.clone()),
    );

    for (id, result) in [
        ("M-OEMCS-1", results.0),
        ("M-OEMCS-3", results.1),
        ("M-OEMCS-6", results.2),
        ("M-NEMJ-1", results.3),
        ("M-NEMJ-2", results.4),
    ] {
        match result {
            Err(ScenarioError::NotExercised(reason)) => assert!(
                reason.contains("extended channel was not opened"),
                "{id}: {reason}"
            ),
            other => panic!("{id}: expected a not-exercised result, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn extended_channel_closed_before_answer_is_not_exercised() {
    let address = get_available_address();
    let pool = mock_mining_server(address).await;
    let endpoint = endpoint(address, AppType::MiningServer);

    let (result, ()) = tokio::join!(mining_scenario("M-OEMCS-1")(endpoint), async {
        pool.wait_for_message_type(0, MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL)
            .await;
        pool.close(0).await;
    });

    match result {
        Err(ScenarioError::NotExercised(reason)) => {
            assert!(
                reason.contains("extended channel was not opened"),
                "{reason}"
            )
        }
        other => panic!("M-OEMCS-1: expected a not-exercised result, got {other:?}"),
    }
}

#[tokio::test]
async fn opened_extended_channel_without_job_is_not_nemj_2_failure() {
    let address = get_available_address();
    let pool = mock_mining_server(address).await;
    let endpoint = endpoint(address, AppType::MiningServer);
    let nemj_1 = mining_scenario("M-NEMJ-1");
    let nemj_2 = mining_scenario("M-NEMJ-2");

    let (result_1, result_2) = tokio::select! {
        () = answer_open_and_stay_silent(&pool) => {
            panic!("the mock pool stopped before the scenarios finished")
        }
        results = async {
            tokio::join!(nemj_1(endpoint.clone()), nemj_2(endpoint.clone()))
        } => results,
    };

    match result_1 {
        Err(ScenarioError::Failed(reason)) => {
            assert!(
                reason.contains("timeout waiting for any message from endpoint"),
                "{reason}"
            );
        }
        other => panic!("M-NEMJ-1: expected a failed result, got {other:?}"),
    }
    match result_2 {
        Err(ScenarioError::NotExercised(reason)) => {
            assert!(
                reason.contains("no first NewExtendedMiningJob arrived"),
                "{reason}"
            );
        }
        other => panic!("M-NEMJ-2: expected a not-exercised result, got {other:?}"),
    }
}

/// Answers every extended channel open with `.Success`, then sends no job.
async fn answer_open_and_stay_silent(pool: &MockServer) {
    let mut connection = 0;
    loop {
        pool.wait_for_message_type(connection, MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL)
            .await;
        let request_id = std::iter::from_fn(|| pool.next_message(connection))
            .find_map(|(_, message)| match message {
                AnyMessageOwned::Mining(MiningOwned::OpenExtendedMiningChannel(open)) => {
                    Some(open.request_id)
                }
                _ => None,
            })
            .expect("the channel open is queued");
        pool.send(
            connection,
            AnyMessageOwned::Mining(MiningOwned::OpenExtendedMiningChannelSuccess(
                OpenExtendedMiningChannelSuccessOwned {
                    request_id,
                    channel_id: connection as u32 + 1,
                    target: [0xff_u8; 32].into(),
                    extranonce_size: 8,
                    extranonce_prefix: vec![0_u8; 4].try_into().unwrap(),
                    group_channel_id: 0,
                },
            )),
        )
        .await;
        connection += 1;
    }
}
