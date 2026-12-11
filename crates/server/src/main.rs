//! The `apiferry-server` command. Everything else is in lib.rs.
fn main() {
    // The server mostly waits on the network and SQLite: a few worker threads are plenty, and a
    // big machine doesn't idle with one thread (and stack) per core.
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4);
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(workers).enable_all().build().expect("can't start the async runtime");
    rt.block_on(apiferry_server::run_cli())
}
