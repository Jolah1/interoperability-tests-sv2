//! C-SC-7 against mock endpoints with different protocol deployments.

use std::{io::Write, sync::Arc, time::Duration};

use integration_tests_sv2::{
    mocks::{ConnectionId, MockServer, ServerSetupConnection},
    test_responder_credentials,
    utils::get_available_address,
};
use interoperability_tests_sv2::{
    app_type::AppType,
    scenarios::{
        common::setup_connection::unsupported_protocol_rejected, ScenarioError, ScenarioResult,
    },
};
use stratum_apps::{
    network_helpers::accept_noise_connection,
    stratum_core::{
        common_messages_sv2::MESSAGE_TYPE_SETUP_CONNECTION,
        job_declaration_sv2::{
            AllocateMiningJobTokenSuccessOwned, DeclareMiningJobSuccessOwned,
            MESSAGE_TYPE_ALLOCATE_MINING_JOB_TOKEN,
        },
        mining_sv2::{
            OpenMiningChannelErrorOwned, SetCustomMiningJobSuccessOwned,
            MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL,
        },
        parsers_sv2::{
            AnyMessageOwned, JobDeclarationOwned, MiningOwned, TemplateDistributionOwned,
        },
        template_distribution_sv2::{
            NewTemplateOwned, SetNewPrevHashOwned, MESSAGE_TYPE_COINBASE_OUTPUT_CONSTRAINTS,
        },
    },
};
use tokio::net::{TcpListener, TcpStream};

use crate::common::endpoint;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reply {
    /// Answer the probe with a message from the probed protocol's family.
    Serves,
    /// Answer the probe with a valid response, then close the connection.
    ServesThenClose,
    /// Leave the connection open and answer nothing.
    Silent,
    /// Leave the connection open without answering its `SetupConnection`.
    SetupSilent,
    /// Answer `SetupConnection` with a framed message that is neither
    /// `.Success` nor `.Error`.
    NonSetupResponse,
    /// Answer the probe with a message from another protocol family.
    WrongFamily,
    /// Answer the probe with a message from the right family, but not one that
    /// answers the request.
    Unexpected,
    /// Close the connection as soon as the endpoint accepts the probe's `SetupConnection`.
    CloseBeforeProbe,
    /// Close the connection after receiving the probe's opening request.
    CloseAfterProbe,
    /// Close the connection without answering its `SetupConnection`.
    CloseBeforeSetup,
}

#[derive(Clone, Copy, Debug)]
enum SilenceOutcome {
    /// The spec mandates a first server response, so silence fails.
    Failed(&'static str),
    /// The spec does not mandate a first server response, so silence is not
    /// exercised.
    NotExercised(&'static str),
}

#[tokio::test]
async fn passes_when_other_protocols_are_rejected() {
    let result = run(vec![], Reply::Silent).await;
    let detail = result.expect("rejections pass").expect("pass detail");
    assert!(detail.contains("protocol=1"), "{detail}");
    assert!(detail.contains("protocol=2"), "{detail}");
    assert!(detail.contains("rejected"), "{detail}");
}

#[tokio::test]
async fn passes_when_endpoint_also_serves_job_declaration() {
    let result = run(vec![AppType::JobDeclarationServer], Reply::Serves).await;
    let detail = result
        .expect("multi-protocol endpoint passes")
        .expect("pass detail");
    assert!(detail.contains("protocol=1"), "{detail}");
    assert!(detail.contains("also served"), "{detail}");
    assert!(detail.contains("protocol=2"), "{detail}");
    assert!(detail.contains("rejected"), "{detail}");
}

#[tokio::test]
async fn passes_when_endpoint_serves_both_other_protocols() {
    let result = run(
        vec![AppType::JobDeclarationServer, AppType::TemplateProvider],
        Reply::Serves,
    )
    .await;
    let detail = result
        .expect("multi-protocol endpoint passes")
        .expect("pass detail");
    assert_eq!(detail.matches("also served").count(), 2, "{detail}");
}

#[tokio::test]
async fn peer_close_without_setup_response_is_a_failure() {
    match run(vec![], Reply::CloseBeforeSetup).await {
        Err(ScenarioError::Failed(reason)) => {
            assert!(reason.contains("protocol=1"), "{reason}");
            assert!(reason.contains("protocol=2"), "{reason}");
            assert_eq!(
                reason
                    .matches("connection closed before a SetupConnection response")
                    .count(),
                2,
                "{reason}"
            );
            assert!(
                reason.contains("§3.6.1 requires SetupConnection.Success or SetupConnection.Error"),
                "{reason}"
            );
        }
        other => panic!("expected a failed result, got {other:?}"),
    }
}

/// A connection that breaks before a `SetupConnection` response says nothing
/// about the endpoint, so the probe stays not exercised instead of failing.
#[tokio::test]
async fn transport_failure_before_setup_response_is_not_exercised() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let peer = tokio::spawn(async move {
        let credentials = test_responder_credentials();
        for _ in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            let stream = stream.into_std().unwrap();
            let mut raw = stream.try_clone().unwrap();
            let (mut reader, writer) =
                accept_noise_connection(TcpStream::from_std(stream).unwrap(), &credentials)
                    .await
                    .unwrap()
                    .into_split();
            // Take the client's `SetupConnection`, then break the connection while it waits
            // for the response.
            reader.read_frame().await.unwrap();
            raw.write_all(&[0; 5]).unwrap();
            drop((reader, writer, raw));
        }
    });

    let result = unsupported_protocol_rejected(endpoint(address, AppType::MiningServer)).await;
    tokio::time::timeout(Duration::from_secs(15), peer)
        .await
        .expect("the peer accepted both probe connections")
        .unwrap();

    match result {
        Err(ScenarioError::NotExercised(reason)) => {
            assert_eq!(
                reason
                    .matches("connection failed before a SetupConnection response")
                    .count(),
                2,
                "{reason}"
            );
        }
        other => panic!("expected a not-exercised result, got {other:?}"),
    }
}

#[tokio::test]
async fn setup_connection_silence_is_a_failure() {
    match run(vec![], Reply::SetupSilent).await {
        Err(ScenarioError::Failed(reason)) => {
            assert!(reason.contains("protocol=1"), "{reason}");
            assert!(reason.contains("protocol=2"), "{reason}");
            assert!(
                reason.contains("no SetupConnection response within 10s"),
                "{reason}"
            );
            assert!(
                reason.contains("§3.6.1 requires SetupConnection.Success or SetupConnection.Error"),
                "{reason}"
            );
        }
        other => panic!("expected a failed result, got {other:?}"),
    }
}

#[tokio::test]
async fn non_setup_first_message_is_a_failure() {
    match run(vec![], Reply::NonSetupResponse).await {
        Err(ScenarioError::Failed(reason)) => {
            assert_eq!(
                reason
                    .matches("expected SetupConnection.Success or SetupConnection.Error")
                    .count(),
                2,
                "{reason}"
            );
            assert!(reason.contains("protocol=1"), "{reason}");
            assert!(reason.contains("protocol=2"), "{reason}");
            assert!(reason.contains("OpenMiningChannelError"), "{reason}");
        }
        other => panic!("expected a failed result, got {other:?}"),
    }
}

#[tokio::test]
async fn mining_silence_is_a_failure() {
    assert_opening_silence(
        AppType::JobDeclarationServer,
        AppType::MiningServer,
        SilenceOutcome::Failed("OpenExtendedMiningChannel"),
    )
    .await;
}

#[tokio::test]
async fn template_distribution_silence_is_a_failure() {
    assert_opening_silence(
        AppType::MiningServer,
        AppType::TemplateProvider,
        SilenceOutcome::Failed("CoinbaseOutputConstraints"),
    )
    .await;
}

#[tokio::test]
async fn job_declaration_silence_is_not_exercised() {
    assert_opening_silence(
        AppType::MiningServer,
        AppType::JobDeclarationServer,
        SilenceOutcome::NotExercised("AllocateMiningJobToken"),
    )
    .await;
}

#[tokio::test]
async fn wrong_protocol_family_is_a_failure() {
    match run(vec![AppType::JobDeclarationServer], Reply::WrongFamily).await {
        Err(ScenarioError::Failed(reason)) => {
            assert!(reason.contains("protocol=1"), "{reason}");
            assert!(reason.contains("Mining Protocol"), "{reason}");
        }
        other => panic!("expected a failed result, got {other:?}"),
    }
}

#[tokio::test]
async fn unrelated_mining_response_is_a_failure() {
    match run_as(
        AppType::JobDeclarationServer,
        vec![AppType::MiningServer],
        Reply::Unexpected,
    )
    .await
    {
        Err(ScenarioError::Failed(reason)) => {
            assert!(reason.contains("protocol=0"), "{reason}");
            assert!(reason.contains("SetCustomMiningJob"), "{reason}");
            assert!(
                reason.contains(
                    "expected OpenExtendedMiningChannel.Success or OpenMiningChannel.Error"
                ),
                "{reason}"
            );
        }
        other => panic!("expected a failed result, got {other:?}"),
    }
}

#[tokio::test]
async fn unrelated_job_declaration_response_is_a_failure() {
    match run(vec![AppType::JobDeclarationServer], Reply::Unexpected).await {
        Err(ScenarioError::Failed(reason)) => {
            assert!(reason.contains("protocol=1"), "{reason}");
            assert!(reason.contains("DeclareMiningJob"), "{reason}");
            assert!(
                reason.contains("expected AllocateMiningJobToken.Success"),
                "{reason}"
            );
        }
        other => panic!("expected a failed result, got {other:?}"),
    }
}

#[tokio::test]
async fn unrelated_template_distribution_response_is_a_failure() {
    match run(vec![AppType::TemplateProvider], Reply::Unexpected).await {
        Err(ScenarioError::Failed(reason)) => {
            assert!(reason.contains("protocol=2"), "{reason}");
            assert!(reason.contains("SetNewPrevHash"), "{reason}");
            assert!(reason.contains("expected NewTemplate"), "{reason}");
        }
        other => panic!("expected a failed result, got {other:?}"),
    }
}

#[tokio::test]
async fn job_declaration_target_probes_mining_and_template_distribution() {
    let result = run_as(
        AppType::JobDeclarationServer,
        vec![AppType::MiningServer, AppType::TemplateProvider],
        Reply::Serves,
    )
    .await;
    let detail = result
        .expect("multi-protocol endpoint passes")
        .expect("pass detail");
    assert_eq!(detail.matches("also served").count(), 2, "{detail}");
    assert!(detail.contains("protocol=0"), "{detail}");
    assert!(detail.contains("protocol=2"), "{detail}");
}

#[tokio::test]
async fn reply_sent_before_close_is_read() {
    let result = run(
        vec![AppType::JobDeclarationServer, AppType::TemplateProvider],
        Reply::ServesThenClose,
    )
    .await;
    let detail = result
        .expect("replies sent before close are read")
        .expect("pass detail");
    assert_eq!(detail.matches("also served").count(), 2, "{detail}");
}

#[tokio::test]
async fn connection_closed_while_waiting_is_not_exercised() {
    match run(
        vec![AppType::JobDeclarationServer, AppType::TemplateProvider],
        Reply::CloseAfterProbe,
    )
    .await
    {
        Err(ScenarioError::NotExercised(reason)) => {
            assert!(reason.contains("protocol=1"), "{reason}");
            assert!(reason.contains("protocol=2"), "{reason}");
            assert_eq!(
                reason.matches("connection closed before a reply").count(),
                2,
                "{reason}"
            );
        }
        other => panic!("expected a not-exercised result, got {other:?}"),
    }
}

#[tokio::test]
async fn connection_closed_before_the_probe_is_not_exercised() {
    match run(
        vec![AppType::JobDeclarationServer, AppType::TemplateProvider],
        Reply::CloseBeforeProbe,
    )
    .await
    {
        Err(ScenarioError::NotExercised(reason)) => {
            assert_eq!(
                reason.matches("connection closed before a reply").count(),
                2,
                "{reason}"
            );
        }
        other => panic!("expected a not-exercised result, got {other:?}"),
    }
}

/// Asserts the C-SC-7 outcome when `accepted` passes `SetupConnection` and then
/// ignores its opening request. `target` is the app type the suite runs for, so
/// the other two protocols are probed.
async fn assert_opening_silence(target: AppType, accepted: AppType, expected: SilenceOutcome) {
    let result = run_as(target, vec![accepted], Reply::Silent).await;
    let reason = match (expected, result) {
        (SilenceOutcome::Failed(_), Err(ScenarioError::Failed(reason))) => reason,
        (SilenceOutcome::NotExercised(_), Err(ScenarioError::NotExercised(reason))) => reason,
        (expected, other) => panic!("{}: expected {expected:?}, got {other:?}", accepted.name()),
    };

    assert!(
        reason.contains(&protocol_label(accepted)),
        "{}: {reason}",
        accepted.name()
    );
    assert!(
        reason.contains(&protocol_label(other_app_type(target, accepted))),
        "{}: {reason}",
        accepted.name()
    );
    assert!(
        !reason.contains("connection closed"),
        "{}: {reason}",
        accepted.name()
    );

    match expected {
        SilenceOutcome::Failed(request) => {
            assert!(reason.contains(request), "{}: {reason}", accepted.name());
            assert!(
                reason.contains("did not answer"),
                "{}: {reason}",
                accepted.name()
            );
        }
        SilenceOutcome::NotExercised(request) => {
            assert!(
                reason.contains(accepted.name()),
                "{}: {reason}",
                accepted.name()
            );
            assert!(reason.contains(request), "{}: {reason}", accepted.name());
            assert!(reason.contains("sent no"), "{}: {reason}", accepted.name());
        }
    }
}

fn other_app_type(target: AppType, accepted: AppType) -> AppType {
    AppType::ALL
        .into_iter()
        .find(|app_type| *app_type != target && *app_type != accepted)
        .expect("a third protocol exists")
}

fn protocol_label(app_type: AppType) -> String {
    format!("protocol={}", u8::from(app_type.protocol()))
}

async fn run(accepted: Vec<AppType>, reply: Reply) -> ScenarioResult {
    run_as(AppType::MiningServer, accepted, reply).await
}

async fn run_as(app_type: AppType, accepted: Vec<AppType>, reply: Reply) -> ScenarioResult {
    let address = get_available_address();
    let setup = (!matches!(
        reply,
        Reply::SetupSilent | Reply::NonSetupResponse | Reply::CloseBeforeSetup
    ))
    .then(|| {
        ServerSetupConnection::new(
            accepted
                .iter()
                .map(|app_type| (app_type.protocol(), app_type.default_flags())),
        )
    });
    let server = Arc::new(MockServer::new(address, setup).await);
    let responder = tokio::spawn(respond(server.clone(), app_type, accepted, reply));

    let endpoint = endpoint(address, app_type);
    let result = unsupported_protocol_rejected(endpoint).await;
    responder.abort();
    drop(server);
    result
}

/// Answers the probes the endpoint's `SetupConnection` configuration accepted, in the order
/// C-SC-7 opens their connections.
async fn respond(server: Arc<MockServer>, target: AppType, accepted: Vec<AppType>, reply: Reply) {
    for (id, probed) in probe_order(target).into_iter().enumerate() {
        let id = id as ConnectionId;
        server.wait_for_connection(id).await;
        if reply == Reply::CloseBeforeSetup {
            server.close(id).await;
            continue;
        }
        if reply == Reply::SetupSilent {
            continue;
        }
        if reply == Reply::NonSetupResponse {
            server
                .wait_for_message_type(id, MESSAGE_TYPE_SETUP_CONNECTION)
                .await;
            server.send(id, mining_reply()).await;
            continue;
        }
        if !accepted.contains(&probed) {
            // The server already answered `SetupConnection.Error` and closed.
            continue;
        }
        if reply == Reply::CloseBeforeProbe {
            server.close(id).await;
            continue;
        }

        server
            .wait_for_message_type(id, expected_opening_type(probed))
            .await;

        match reply {
            Reply::Serves => server.send(id, serving_reply(probed)).await,
            Reply::ServesThenClose => {
                server.send(id, serving_reply(probed)).await;
                server.close(id).await;
            }
            Reply::WrongFamily => server.send(id, wrong_family_reply(probed)).await,
            Reply::Unexpected => server.send(id, unexpected_reply(probed)).await,
            Reply::Silent => {}
            Reply::SetupSilent | Reply::NonSetupResponse | Reply::CloseBeforeSetup => {
                unreachable!("handled before the opening request")
            }
            Reply::CloseAfterProbe => server.close(id).await,
            Reply::CloseBeforeProbe => unreachable!("handled before the opening request"),
        }
    }
}

fn probe_order(target: AppType) -> Vec<AppType> {
    AppType::ALL
        .into_iter()
        .filter(|app_type| *app_type != target)
        .collect()
}

fn expected_opening_type(probed: AppType) -> u8 {
    match probed {
        AppType::MiningServer => MESSAGE_TYPE_OPEN_EXTENDED_MINING_CHANNEL,
        AppType::JobDeclarationServer => MESSAGE_TYPE_ALLOCATE_MINING_JOB_TOKEN,
        AppType::TemplateProvider => MESSAGE_TYPE_COINBASE_OUTPUT_CONSTRAINTS,
    }
}

fn serving_reply(probed: AppType) -> AnyMessageOwned {
    match probed {
        AppType::MiningServer => mining_reply(),
        AppType::JobDeclarationServer => job_declaration_reply(),
        AppType::TemplateProvider => new_template_reply(),
    }
}

fn wrong_family_reply(probed: AppType) -> AnyMessageOwned {
    match probed {
        AppType::MiningServer => job_declaration_reply(),
        AppType::JobDeclarationServer | AppType::TemplateProvider => mining_reply(),
    }
}

fn unexpected_reply(probed: AppType) -> AnyMessageOwned {
    match probed {
        AppType::MiningServer => set_custom_mining_job_success_reply(),
        AppType::JobDeclarationServer => declare_mining_job_success_reply(),
        AppType::TemplateProvider => set_new_prev_hash_reply(),
    }
}

fn mining_reply() -> AnyMessageOwned {
    AnyMessageOwned::Mining(MiningOwned::OpenMiningChannelError(
        OpenMiningChannelErrorOwned {
            request_id: 1,
            error_code: "probe"
                .to_string()
                .try_into()
                .expect("the error code fits in STR0_255"),
        },
    ))
}

fn job_declaration_reply() -> AnyMessageOwned {
    AnyMessageOwned::JobDeclaration(JobDeclarationOwned::AllocateMiningJobTokenSuccess(
        AllocateMiningJobTokenSuccessOwned {
            request_id: 1,
            mining_job_token: Vec::<u8>::new()
                .try_into()
                .expect("an empty token fits in B0_255"),
            coinbase_outputs: Vec::<u8>::new()
                .try_into()
                .expect("empty outputs fit in B0_64K"),
        },
    ))
}

fn set_custom_mining_job_success_reply() -> AnyMessageOwned {
    AnyMessageOwned::Mining(MiningOwned::SetCustomMiningJobSuccess(
        SetCustomMiningJobSuccessOwned {
            channel_id: 1,
            request_id: 1,
            job_id: 1,
        },
    ))
}

fn declare_mining_job_success_reply() -> AnyMessageOwned {
    AnyMessageOwned::JobDeclaration(JobDeclarationOwned::DeclareMiningJobSuccess(
        DeclareMiningJobSuccessOwned {
            request_id: 1,
            new_mining_job_token: Vec::<u8>::new()
                .try_into()
                .expect("an empty token fits in B0_255"),
        },
    ))
}

fn new_template_reply() -> AnyMessageOwned {
    AnyMessageOwned::TemplateDistribution(TemplateDistributionOwned::NewTemplate(
        NewTemplateOwned {
            template_id: 1,
            future_template: true,
            version: 536_870_912,
            coinbase_tx_version: 2,
            coinbase_prefix: vec![82, 0]
                .try_into()
                .expect("the coinbase prefix fits in B0_255"),
            coinbase_tx_input_sequence: u32::MAX,
            coinbase_tx_value_remaining: 5_000_000_000,
            coinbase_tx_outputs_count: 1,
            coinbase_tx_outputs: vec![
                0, 0, 0, 0, 0, 0, 0, 0, 38, 106, 36, 170, 33, 169, 237, 226, 246, 28, 63, 113, 209,
                222, 253, 63, 169, 153, 223, 163, 105, 83, 117, 92, 105, 6, 137, 121, 153, 98, 180,
                139, 235, 216, 54, 151, 78, 140, 249,
            ]
            .try_into()
            .expect("the coinbase outputs fit in B0_64K"),
            coinbase_tx_locktime: 0,
            merkle_path: vec![]
                .try_into()
                .expect("an empty merkle path fits in SEQ0_255"),
        },
    ))
}

fn set_new_prev_hash_reply() -> AnyMessageOwned {
    AnyMessageOwned::TemplateDistribution(TemplateDistributionOwned::SetNewPrevHash(
        SetNewPrevHashOwned {
            template_id: 0,
            prev_hash: [0_u8; 32].into(),
            ntime_start: 0,
            n_bits: 0,
            target: [0_u8; 32].into(),
        },
    ))
}
