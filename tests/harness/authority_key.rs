//! The suite must authenticate every scenario connection with the endpoint's own authority key.
//!
//! This uses an authority that is not the shared test authority: if scenario connections still
//! pinned the test key, the positive case below would fail even though preflight used the right
//! one.

use std::time::{SystemTime, UNIX_EPOCH};

use integration_tests_sv2::utils::{get_available_address, try_message_from_frame};
use interoperability_tests_sv2::{
    app_type::AppType, scenarios::common::setup_connection::framed_setup_connection_response,
};
use stratum_apps::{
    key_utils::{Certificate, Secp256k1PublicKey, Secp256k1SecretKey},
    network_helpers::{noise_connection::Connection, ResponderCredentials},
    stratum_core::{
        common_messages_sv2::SetupConnectionSuccessOwned,
        parsers_sv2::{AnyMessageOwned, CommonMessagesOwned},
    },
    utils::types::OutboundFrame,
};
use tokio_util::sync::CancellationToken;

use crate::common::endpoint_with_authority;

const STATIC_SECRET: &str = "24Zfqe5i5LQVc8yV6okoMpiQn7DohfxTBRJSgBKeH65oS6Gtkd";
const AUTHORITY_SECRET: &str = "zmBEmPhqo3A92FkiLVvyCz6htc3e53ph3ZbD4ASqGaLjwnFLi";

#[tokio::test]
async fn scenario_connections_use_the_endpoint_authority_key() {
    let authority_secret: Secp256k1SecretKey = AUTHORITY_SECRET.parse().unwrap();
    let authority_public = Secp256k1PublicKey::from(authority_secret);
    let static_secret: Secp256k1SecretKey = STATIC_SECRET.parse().unwrap();
    let static_public = Secp256k1PublicKey::from(static_secret);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as u32;
    let certificate = Certificate::sign(
        &static_public,
        &authority_secret,
        now.saturating_sub(60),
        now + 3_600,
    );
    let credentials = ResponderCredentials::PreIssued {
        static_private_key: static_secret,
        certificate,
        authority_public_key: Some(authority_public),
    };

    let address = get_available_address();
    let listener = tokio::net::TcpListener::bind(address).await.unwrap();
    let server = tokio::spawn(serve(listener, credentials));

    let endpoint = endpoint_with_authority(
        address,
        AppType::MiningServer,
        &authority_public.to_string(),
    );
    let result = framed_setup_connection_response(endpoint).await;

    server.abort();
    let detail = result
        .expect("the endpoint's own authority key authenticates the scenario connection")
        .expect("pass detail");
    assert_eq!(detail, "used_version=2");
}

async fn serve(listener: tokio::net::TcpListener, credentials: ResponderCredentials) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let credentials = credentials.clone();
        tokio::spawn(async move {
            let responder = credentials.responder().await.unwrap();
            let Ok((receiver, sender)) =
                Connection::accept::<OutboundFrame>(stream, responder, CancellationToken::new())
                    .await
            else {
                return;
            };
            while let Ok(mut frame) = receiver.recv().await {
                let Some((_, message)) = try_message_from_frame(&mut frame) else {
                    return;
                };
                if matches!(
                    message,
                    AnyMessageOwned::Common(CommonMessagesOwned::SetupConnection(_))
                ) {
                    let success = AnyMessageOwned::Common(
                        CommonMessagesOwned::SetupConnectionSuccess(SetupConnectionSuccessOwned {
                            used_version: 2,
                            flags: 0,
                        }),
                    );
                    if sender
                        .send(OutboundFrame::from_message(success).unwrap())
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        });
    }
}
