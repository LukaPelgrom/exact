#[path = "../tests/fixtures/delivery.rs"]
mod delivery_fixture;
mod delivery_tests;
#[cfg(unix)]
mod game_tests;
mod hybrid_verify_ibc_tests;
mod hybrid_verify_tests;
mod hybrid_verify_vectors_tests;
#[path = "../tests/fixtures/modules.rs"]
mod modules_fixture;
mod native_views_tests;
#[cfg(unix)]
mod sdk_tests;
mod tests;
mod world_table_tests;
