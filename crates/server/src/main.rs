//! The `apiferry-server` command. Everything else is in lib.rs.
#[tokio::main]
async fn main() {
    apiferry_server::run_cli().await
}
