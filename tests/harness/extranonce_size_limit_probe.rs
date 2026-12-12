//! Regression tests for https://github.com/stratum-mining/interoperability-tests-sv2/issues/25.
//!
//! §5.3.4 and §5.3.5 cap `extranonce_size` at 32 bytes. M-OEMCS-6 must fail a
//! pool that grants more, and must pass a pool that stays within the limit or
//! refuses. A pool that grants fewer bytes than requested is left to
//! M-OEMCS-3, and a pool that never answers leaves M-OEMCS-6 not exercised.

use integration_tests_sv2::{mocks::MockServer, utils::get_available_address};
use interoperability_tests_sv2::{
    app_type::AppType,
    scenarios::{ScenarioError, ScenarioResult},
};
use stratum_apps::stratum_core::{
    mining_sv2::{
        OpenExtendedMiningChannelSuccessOwned, OpenMiningChannelErrorOwned,
        MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL,
    },
    parsers_sv2::{AnyMessageOwned, MiningOwned},
};

use crate::common::{endpoint, mining_scenario, mock_mining_server};

const ERROR_CODE: &str = "refused-by-harness";

/// How a mock pool answers an `OpenExtendedMiningChannel`, given its
/// `min_extranonce_size`: `Some(size)` grants `size` bytes, `None` refuses.
type Policy = fn(u16) -> Option<u16>;

#[tokio::test]
async fn fails_pool_that_grants_more_than_the_limit() {
    let message = expect_failure(|_| Some(33)).await;
    assert!(
        message.contains("min_extranonce_size=32") && message.contains("extranonce_size=33"),
        "{message}"
    );
}

#[tokio::test]
async fn fails_pool_that_grants_every_request() {
    let message = expect_failure(Some).await;
    assert!(
        message.contains("min_extranonce_size=33") && message.contains("extranonce_size=33"),
        "{message}"
    );
}

/// A pool that reads `min_extranonce_size` as a signed 16-bit value sees
/// 65535 as -1, so its range check lets that request through and it grants
/// the requested size.
#[tokio::test]
async fn fails_pool_that_wraps_min_extranonce_size() {
    let message = expect_failure(|min| (min as i16 <= 32).then_some(min)).await;
    assert!(
        message.contains("min_extranonce_size=65535") && message.contains("extranonce_size=65535"),
        "{message}"
    );
}

/// Granting 32 bytes to a request above the limit grants fewer than
/// requested, which is M-OEMCS-3's failure mode.
#[tokio::test]
async fn passes_pool_that_caps_requests_at_the_limit() {
    let detail = expect_pass(|min| Some(min.min(32))).await;
    for min in [32, 33, 65535] {
        assert!(
            detail.contains(&format!("min={min} -> extranonce_size=32")),
            "{detail}"
        );
    }
}

#[tokio::test]
async fn silent_pool_is_not_exercised() {
    let address = get_available_address();
    let _pool = mock_mining_server(address).await;

    match mining_scenario("M-OEMCS-6")(endpoint(address, AppType::MiningServer)).await {
        Err(ScenarioError::NotExercised(reason)) => assert!(
            reason.contains("min_extranonce_size=32: extended channel was not opened"),
            "{reason}"
        ),
        other => panic!("expected M-OEMCS-6 to be not exercised, got {other:?}"),
    }
}

#[tokio::test]
async fn passes_pool_that_refuses_every_open() {
    let detail = expect_pass(|_| None).await;
    for min in [32, 33, 65535] {
        assert!(
            detail.contains(&format!("min={min} -> error_code=")),
            "{detail}"
        );
    }
    assert_eq!(detail.matches(ERROR_CODE).count(), 3, "{detail}");
}

#[tokio::test]
async fn passes_pool_that_grants_up_to_the_limit() {
    let detail = expect_pass(|min| (min <= 32).then_some(32)).await;
    assert!(detail.contains("min=32 -> extranonce_size=32"), "{detail}");
    for min in [33, 65535] {
        assert!(
            detail.contains(&format!("min={min} -> error_code=")),
            "{detail}"
        );
    }
}

async fn expect_failure(policy: Policy) -> String {
    match run(policy).await {
        Err(ScenarioError::Failed(message)) => message,
        other => panic!("expected M-OEMCS-6 to fail, got {other:?}"),
    }
}

async fn expect_pass(policy: Policy) -> String {
    run(policy)
        .await
        .expect("M-OEMCS-6 passes")
        .expect("pass detail")
}

async fn run(policy: Policy) -> ScenarioResult {
    let address = get_available_address();
    let pool = mock_mining_server(address).await;
    let scenario = mining_scenario("M-OEMCS-6");

    tokio::select! {
        () = serve(&pool, policy) => panic!("the mock pool stopped before M-OEMCS-6 finished"),
        result = scenario(endpoint(address, AppType::MiningServer)) => result,
    }
}

/// Answers the `OpenExtendedMiningChannel` on each connection, in order, as
/// `policy` decides. The scenario opens one fresh connection per probe.
async fn serve(pool: &MockServer, policy: Policy) {
    let mut connection = 0;
    loop {
        pool.wait_for_message_type(connection, MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL)
            .await;
        let open = std::iter::from_fn(|| pool.next_message(connection))
            .find_map(|(_, message)| match message {
                AnyMessageOwned::Mining(MiningOwned::OpenExtendedMiningChannel(open)) => Some(open),
                _ => None,
            })
            .expect("OpenExtendedMiningChannel is queued");

        let answer = match policy(open.min_extranonce_size) {
            Some(extranonce_size) => MiningOwned::OpenExtendedMiningChannelSuccess(
                OpenExtendedMiningChannelSuccessOwned {
                    request_id: open.request_id,
                    channel_id: 1,
                    target: [0xff_u8; 32].into(),
                    extranonce_prefix: vec![0_u8; 4].try_into().unwrap(),
                    group_channel_id: 0,
                    extranonce_size,
                },
            ),
            None => MiningOwned::OpenMiningChannelError(OpenMiningChannelErrorOwned {
                request_id: open.request_id,
                error_code: ERROR_CODE
                    .try_into()
                    .expect("the error code is valid STR0_255"),
            }),
        };
        pool.send(connection, AnyMessageOwned::Mining(answer)).await;

        connection += 1;
    }
}
