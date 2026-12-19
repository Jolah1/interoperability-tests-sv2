//! M-OSMC-3 against mock pools that answer a standard channel open in different ways.

use std::{io::Write, time::Duration};

use integration_tests_sv2::{
    mocks::{MockServer, ServerSetupConnection},
    test_responder_credentials,
    utils::get_available_address,
};
use interoperability_tests_sv2::{
    app_type::AppType,
    scenarios::{ScenarioError, ScenarioResult},
};
use stratum_apps::{
    network_helpers::accept_noise_connection,
    stratum_core::{
        common_messages_sv2::{Protocol, SetupConnectionSuccessOwned},
        mining_sv2::{
            OpenMiningChannelErrorOwned, OpenStandardMiningChannelSuccessOwned, SetTargetOwned,
            MESSAGE_TYPE_OPEN_STANDARD_MINING_CHANNEL,
        },
        parsers_sv2::{AnyMessageOwned, CommonMessagesOwned, MiningOwned},
    },
    utils::types::OutboundFrame,
};
use tokio::net::{TcpListener, TcpStream};

use crate::common::{endpoint, mining_scenario, mock_mining_server};

/// `REQUIRES_EXTENDED_CHANNELS` in `SetupConnection.Success.flags` (§5.3.1).
const REQUIRES_EXTENDED_CHANNELS: u32 = 1 << 1;

#[derive(Clone, Copy)]
enum Answer {
    Success,
    Error,
    SuccessThenClose,
    UnrelatedThenSuccess,
    Silent,
    Close,
}

#[tokio::test]
async fn success_passes() {
    let detail = run(Answer::Success).await.expect("passes").expect("detail");
    assert!(
        detail.contains("OpenStandardMiningChannel.Success"),
        "{detail}"
    );
}

#[tokio::test]
async fn error_passes() {
    let detail = run(Answer::Error).await.expect("passes").expect("detail");
    assert!(detail.contains("OpenMiningChannel.Error"), "{detail}");
}

#[tokio::test]
async fn answer_sent_before_close_is_read() {
    let detail = run(Answer::SuccessThenClose)
        .await
        .expect("passes")
        .expect("detail");
    assert!(
        detail.contains("OpenStandardMiningChannel.Success"),
        "{detail}"
    );
}

#[tokio::test]
async fn unrelated_message_before_the_answer_is_skipped() {
    let detail = run(Answer::UnrelatedThenSuccess)
        .await
        .expect("passes")
        .expect("detail");
    assert!(
        detail.contains("OpenStandardMiningChannel.Success"),
        "{detail}"
    );
}

#[tokio::test]
async fn silence_is_a_failure() {
    match run(Answer::Silent).await {
        Err(ScenarioError::Failed(reason)) => {
            assert!(reason.contains("§5.3.2 requires one of them"), "{reason}")
        }
        other => panic!("expected a failed result, got {other:?}"),
    }
}

#[tokio::test]
async fn close_without_answer_is_a_failure() {
    match run(Answer::Close).await {
        Err(ScenarioError::Failed(reason)) => assert!(
            reason.contains("closed the connection without answering"),
            "{reason}"
        ),
        other => panic!("expected a failed result, got {other:?}"),
    }
}

/// A server that requires extended channels must not be asked for a standard one.
#[tokio::test]
async fn requires_extended_channels_is_not_exercised() {
    let address = get_available_address();
    let _pool = MockServer::new(
        address,
        Some(ServerSetupConnection::new([(
            Protocol::MiningProtocol,
            REQUIRES_EXTENDED_CHANNELS,
        )])),
    )
    .await;

    match mining_scenario("M-OSMC-3")(endpoint(address, AppType::MiningServer)).await {
        Err(ScenarioError::NotExercised(reason)) => {
            assert!(reason.contains("REQUIRES_EXTENDED_CHANNELS"), "{reason}")
        }
        other => panic!("expected a not-exercised result, got {other:?}"),
    }
}

#[tokio::test]
async fn refused_setup_connection_is_not_exercised() {
    let address = get_available_address();
    let _pool = MockServer::new(
        address,
        Some(ServerSetupConnection::new([(
            Protocol::JobDeclarationProtocol,
            0,
        )])),
    )
    .await;

    match mining_scenario("M-OSMC-3")(endpoint(address, AppType::MiningServer)).await {
        Err(ScenarioError::NotExercised(reason)) => {
            assert!(reason.contains("refused SetupConnection"), "{reason}")
        }
        other => panic!("expected a not-exercised result, got {other:?}"),
    }
}

/// A connection that breaks while waiting for the answer says nothing about the endpoint.
#[tokio::test]
async fn transport_failure_is_not_exercised() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let peer = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let stream = stream.into_std().unwrap();
        let mut raw = stream.try_clone().unwrap();
        let (mut reader, mut writer) = accept_noise_connection(
            TcpStream::from_std(stream).unwrap(),
            &test_responder_credentials(),
        )
        .await
        .unwrap()
        .into_split();
        reader.read_frame().await.unwrap();
        writer
            .write_frame(
                OutboundFrame::from_message(AnyMessageOwned::Common(
                    CommonMessagesOwned::SetupConnectionSuccess(SetupConnectionSuccessOwned {
                        used_version: 2,
                        flags: 0,
                    }),
                ))
                .unwrap(),
            )
            .await
            .unwrap();
        // Take the channel open, then break the connection while the client waits for the
        // answer.
        reader.read_frame().await.unwrap();
        raw.write_all(&[0; 5]).unwrap();
        drop((reader, writer, raw));
    });

    let result = mining_scenario("M-OSMC-3")(endpoint(address, AppType::MiningServer)).await;
    tokio::time::timeout(Duration::from_secs(15), peer)
        .await
        .expect("the peer accepted the connection")
        .unwrap();

    match result {
        Err(ScenarioError::NotExercised(reason)) => {
            assert!(reason.contains("the connection failed"), "{reason}")
        }
        other => panic!("expected a not-exercised result, got {other:?}"),
    }
}

/// Runs M-OSMC-3 against a mock pool that answers the channel open with `answer`.
async fn run(answer: Answer) -> ScenarioResult {
    let address = get_available_address();
    let pool = mock_mining_server(address).await;
    let scenario = mining_scenario("M-OSMC-3")(endpoint(address, AppType::MiningServer));
    tokio::select! {
        () = respond(&pool, answer) => panic!("the mock pool stopped before the scenario finished"),
        result = scenario => result,
    }
}

async fn respond(pool: &MockServer, answer: Answer) {
    pool.wait_for_message_type(0, MESSAGE_TYPE_OPEN_STANDARD_MINING_CHANNEL)
        .await;
    let request_id = std::iter::from_fn(|| pool.next_message(0))
        .find_map(|(_, message)| match message {
            AnyMessageOwned::Mining(MiningOwned::OpenStandardMiningChannel(open)) => {
                Some(open.request_id)
            }
            _ => None,
        })
        .expect("the channel open is queued");
    let success = AnyMessageOwned::Mining(MiningOwned::OpenStandardMiningChannelSuccess(
        OpenStandardMiningChannelSuccessOwned {
            request_id,
            channel_id: 1,
            target: [0xff_u8; 32].into(),
            extranonce_prefix: vec![0_u8; 4].try_into().unwrap(),
            group_channel_id: 0,
        },
    ));
    match answer {
        Answer::Success => pool.send(0, success).await,
        Answer::UnrelatedThenSuccess => {
            pool.send(
                0,
                AnyMessageOwned::Mining(MiningOwned::SetTarget(SetTargetOwned {
                    channel_id: 1,
                    target: [0xff_u8; 32].into(),
                })),
            )
            .await;
            pool.send(0, success).await;
        }
        Answer::SuccessThenClose => {
            pool.send(0, success).await;
            pool.close(0).await;
        }
        Answer::Error => {
            pool.send(
                0,
                AnyMessageOwned::Mining(MiningOwned::OpenMiningChannelError(
                    OpenMiningChannelErrorOwned {
                        request_id,
                        error_code: "unknown-user".to_string().try_into().unwrap(),
                    },
                )),
            )
            .await
        }
        Answer::Close => pool.close(0).await,
        Answer::Silent => {}
    }
    std::future::pending::<()>().await
}
