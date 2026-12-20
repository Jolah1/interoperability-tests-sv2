use integration_tests_sv2::{
    start_pool, start_template_provider, start_tracing, sv2_tp_config,
    template_provider::DifficultyLevel, TEST_AUTHORITY_PUBLIC_KEY,
};
use interoperability_tests_sv2::{app_type::AppType, endpoint::Endpoint, runner::run_suite};

#[tokio::test]
async fn suite_passes_against_sri_pool() {
    start_tracing();
    let (_tp, tp_addr) = start_template_provider(None, DifficultyLevel::Low);
    let (pool, pool_addr, _) = start_pool(sv2_tp_config(tp_addr), vec![], vec![], false, 1).await;

    let endpoint = Endpoint {
        addr: pool_addr,
        app_type: AppType::MiningServer,
        user_identity: "interoperability_tests_sv2".to_string(),
        authority_public_key: TEST_AUTHORITY_PUBLIC_KEY.parse().unwrap(),
    };
    let reports = run_suite(&endpoint)
        .await
        .expect("the SRI pool presents a certificate from the test authority");
    pool.shutdown().await;

    super::common::assert_suite(&reports);
}
