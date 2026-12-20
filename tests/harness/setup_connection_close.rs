//! Regression tests for a compliant `SetupConnection.Error` followed by close.
//!
//! §3.6.3 says the server sends `SetupConnection.Error` prior to closing the
//! connection. The mock reports a close only once every frame received before
//! it is queued, and the generic read checks the queue before the close reason,
//! so an `Error` followed by a close still yields the error frame instead of
//! being reported as a close without a response.

use integration_tests_sv2::{
    mocks::{MockServer, ServerSetupConnection},
    utils::get_available_address,
};
use interoperability_tests_sv2::{
    app_type::AppType,
    scenarios::common::setup_connection::{
        framed_setup_connection_response, unsupported_version_rejected,
    },
};
use stratum_apps::stratum_core::common_messages_sv2::Protocol;

use crate::common::{endpoint, mock_mining_server};

#[tokio::test]
async fn c_sc_8_reads_error_before_close() {
    let address = get_available_address();
    let _server = mock_mining_server(address).await;

    let result = unsupported_version_rejected(endpoint(address, AppType::MiningServer)).await;

    let detail = result
        .expect("an Error response followed by close is a pass")
        .expect("pass detail");
    assert_eq!(detail, "(3,3), (3,2), (1,1) rejected");
}

#[tokio::test]
async fn c_scs_1_reads_error_before_close() {
    let address = get_available_address();
    let _server = MockServer::new(
        address,
        Some(ServerSetupConnection::new(Vec::<(Protocol, u32)>::new())),
    )
    .await;

    let result = framed_setup_connection_response(endpoint(address, AppType::MiningServer)).await;

    let detail = result
        .expect("an Error response followed by close is a pass")
        .expect("pass detail");
    assert!(detail.contains("error_code="), "{detail}");
}
